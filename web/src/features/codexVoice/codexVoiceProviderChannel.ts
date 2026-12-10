import { asRecord, failureCode } from "./codexVoiceProtocol";

const MAX_PENDING_PROVIDER_COMMANDS = 128;
const MAX_UNCONFIRMED_CONTEXTS = 1024;
const CONTEXT_ACK_TIMEOUT_MS = 30_000;
const TRANSPORT_WAIT_TIMEOUT_MS = 15_000;
const MAX_BUFFERED_BYTES = 256 * 1024;
const OUTPUT_PREPARE_TIMEOUT_MS = 10_000;
const MAX_OUTPUT_PREPARE_RETRIES = 3;
const OUTPUT_BATCH_DELAY_MS = 150;
const MAX_OUTPUT_BATCH_CHARS = 16_000;
// The private Realtime protocol limits each context append to 500 tokens.
// UTF-8 bytes are a conservative token budget; enforce it after coalescing and
// preflight, where the final text can differ from the server's original chunks.
const MAX_CONTEXT_TEXT_BYTES = 500;
const utf8 = new TextEncoder();

export type CodexVoiceOutputStatus = {
  queued: number;
  blocked: "preparing" | "retrying" | "connection" | "backpressure" | null;
};

function contextText(command: unknown): string | null {
  const record = asRecord(command);
  if (
    (record?.type !== "session.context.append" && record?.type !== "delegation.context.append") ||
    !Array.isArray(record.content) ||
    record.content.length !== 1
  )
    return null;
  const item = asRecord(record.content[0]);
  return item?.type === "input_text" && typeof item.text === "string" ? item.text : null;
}

function speakableText(command: unknown): string | null {
  return asRecord(command)?.channel === "speakable" ? contextText(command) : null;
}

function contextFrames(command: unknown): unknown[] {
  const text = contextText(command);
  if (text === null || utf8.encode(text).length <= MAX_CONTEXT_TEXT_BYTES) return [command];
  const frames: unknown[] = [];
  let chunk = "";
  let bytes = 0;
  const append = () =>
    frames.push({ ...asRecord(command), content: [{ type: "input_text", text: chunk }] });
  for (const character of text) {
    const size = utf8.encode(character).length;
    if (bytes + size > MAX_CONTEXT_TEXT_BYTES) {
      append();
      chunk = "";
      bytes = 0;
    }
    chunk += character;
    bytes += size;
  }
  if (chunk) append();
  return frames;
}

function sameEnvelope(left: unknown, right: unknown): boolean {
  const a = asRecord(left);
  const b = asRecord(right);
  return (
    a?.type === b?.type &&
    a?.delegation_item_id === b?.delegation_item_id &&
    a?._cccc_result_id === b?._cccc_result_id
  );
}

/** A context receipt as the host needs it to place a confirmed switch in the provider's audio. */
export type ContextAck = {
  type: string;
  start_ms?: number;
  end_ms?: number;
  switch_request_id?: string;
};

/** The provider's audio position as it reported it; the host judges the range. */
function audioMs(value: unknown): number | undefined {
  return typeof value === "number" ? value : undefined;
}

export class CodexVoiceProviderChannel {
  private channel: RTCDataChannel | null = null;
  private pending: unknown[] = [];
  private unconfirmed: { type: string; sentAt: number; switchRequestId?: string }[] = [];
  private contextAck: ContextAck | null = null;
  /** A switch sent and not yet confirmed by the host; context of its kind waits for it. */
  private switchHold: string | null = null;
  /**
   * The latest open turn of each speaker, with its start in the provider's audio. A later turn of
   * the same speaker takes an unfinished one's place, so a turn the provider never closes holds a
   * notification only until the next one starts.
   */
  private openTurns = new Map<"user" | "assistant", { key: string; startMs?: number }>();
  /** Open turns without an audio start: nothing can prove them superseded, so each waits for its end. */
  private rangelessTurns = new Set<string>();
  private notificationsPaused = false;
  private heldContext: unknown[] = [];
  private sent = 0;
  private acknowledged = 0;
  private speechTurnsCompleted = 0;
  private ackTimer: ReturnType<typeof setTimeout> | null = null;
  private warned = false;
  private output: unknown[] = [];
  private outputTimer: ReturnType<typeof setTimeout> | null = null;
  private transportTimer: ReturnType<typeof setTimeout> | null = null;
  private prepareTimer: ReturnType<typeof setTimeout> | null = null;
  private prepareAbort: AbortController | null = null;
  private prepareRetries = 0;
  private retryTimer: ReturnType<typeof setTimeout> | null = null;
  private prepareFailures = 0;
  private preparingOutput: unknown = null;
  private rejectedResultId: string | null = null;
  private ended = false;

  constructor(
    private readonly onMessage: (data: unknown) => void,
    private readonly onFailure: (code: string) => void,
    private readonly isStopping: () => boolean,
    private readonly onUnconfirmed: () => void,
    private readonly onOutputSubmitted: (resultId: string) => void = () => {},
    private readonly prepareOutput?: (
      resultId: string,
      signal: AbortSignal,
    ) => Promise<unknown | null>,
    private readonly onStateChange: () => void = () => {},
  ) {}

  bind(channel: RTCDataChannel): void {
    this.channel = channel;
    // Binary frames decode synchronously, so every frame keeps its arrival order.
    channel.binaryType = "arraybuffer";
    channel.bufferedAmountLowThreshold = MAX_BUFFERED_BYTES;
    channel.onbufferedamountlow = () => this.scheduleOutput();
    channel.onopen = () => {
      this.clearTransportWait();
      for (const command of this.pending.splice(0)) this.send(command);
      this.scheduleOutput();
      this.onStateChange();
    };
    channel.onmessage = (event) => this.onMessage(event.data);
    channel.onerror = () => {
      if (!this.stopping()) this.fail("provider_event_channel_failed");
    };
    channel.onclose = () => {
      if (!this.stopping()) this.fail("provider_event_channel_closed");
    };
  }

  readyState(): RTCDataChannelState | "closed" {
    return this.channel?.readyState || "closed";
  }

  /** waitForIdle: the host marked a notification to go out only in a quiet moment. */
  send(command: unknown, resultId?: string, waitForIdle = false): void {
    if (this.stopping()) return;
    if (resultId) command = { ...asRecord(command), _cccc_result_id: resultId };
    if (waitForIdle) command = { ...asRecord(command), _cccc_wait_for_idle: true };
    if (speakableText(command) !== null) {
      if (this.output.length >= MAX_UNCONFIRMED_CONTEXTS) {
        this.rejectOverflow(command);
        return;
      }
      this.output.push(command);
      this.scheduleOutput();
      this.onStateChange();
      return;
    }
    if (this.heldBySwitch(command)) {
      if (this.heldContext.length >= MAX_PENDING_PROVIDER_COMMANDS) this.rejectOverflow(command);
      else this.heldContext.push(command);
      return;
    }
    this.sendNow(command);
  }

  /**
   * Sends the host's switch context at once: the host already waited for a quiet moment, so it
   * skips the speech pacing. False means nothing went out, and the call keeps its agent.
   */
  sendSwitchContext(command: unknown, switchRequestId: string): boolean {
    // One frame with the only open receipt of its kind, or the host could not place the switch:
    // a split switch could change what the voice knows before its last part is confirmed.
    if (
      this.stopping() ||
      this.channel?.readyState !== "open" ||
      this.switchHold !== null ||
      asRecord(command)?.type !== "session.context.append" ||
      contextFrames(command).length !== 1 ||
      this.unconfirmed.some((slot) => slot.type === "session.context.appended")
    )
      return false;
    this.switchHold = switchRequestId;
    this.sendNow(command, switchRequestId);
    return true;
  }

  /**
   * The host confirmed this switch: context that waited for it goes out in its original order.
   * The provider's receipt alone does not release it, and a call that ends drops what waited.
   */
  releaseSwitch(switchRequestId: string): void {
    if (this.switchHold !== switchRequestId) return;
    this.switchHold = null;
    for (const command of this.heldContext.splice(0)) this.send(command);
    this.scheduleOutput();
  }

  /** While a switch waits for the host, other context of its kind waits too. */
  private heldBySwitch(command: unknown): boolean {
    return this.switchHold !== null && asRecord(command)?.type === "session.context.append";
  }

  /** The receipt matched last, taken once, for the host to place a confirmed switch. */
  takeContextAck(): ContextAck | null {
    const ack = this.contextAck;
    this.contextAck = null;
    return ack;
  }

  private sendNow(command: unknown, switchRequestId?: string): void {
    const channel = this.channel;
    if (!channel || channel.readyState !== "open") {
      if (this.pending.length >= MAX_PENDING_PROVIDER_COMMANDS) {
        this.rejectOverflow(command);
        return;
      }
      this.pending.push(command);
      this.waitForTransport();
      return;
    }
    let submitted = false;
    try {
      const type = asRecord(command)?.type;
      const contextCommand =
        type === "session.context.append" || type === "delegation.context.append";
      const envelope = asRecord(command);
      const resultId = envelope?._cccc_result_id;
      const wireCommand = envelope ? { ...envelope } : command;
      if (asRecord(wireCommand)) {
        delete (wireCommand as Record<string, unknown>)._cccc_result_id;
        delete (wireCommand as Record<string, unknown>)._cccc_wait_for_idle;
      }
      const frames = contextFrames(wireCommand);
      // Reserve receipt capacity for the entire output before sending any part.
      if (contextCommand && this.unconfirmed.length + frames.length > MAX_UNCONFIRMED_CONTEXTS) {
        this.rejectOverflow(command);
        return;
      }
      // Deliver context independently of speech. The provider owns conversation
      // timing and interruptions; its next turn may need this very result.
      for (const [index, frame] of frames.entries()) {
        channel.send(JSON.stringify(frame));
        submitted = true;
        if (contextCommand) {
          this.sent += 1;
          // A switch counts as appended once its last fragment is.
          const last = index === frames.length - 1;
          this.unconfirmed.push({
            type: `${type}ed`,
            sentAt: Date.now(),
            ...(last && switchRequestId ? { switchRequestId } : {}),
          });
          this.scheduleAckCheck();
        }
      }
      // Partial submission is unknown, not fully submitted or safe to replay.
      if (typeof resultId === "string") {
        this.onOutputSubmitted(resultId);
      }
    } catch {
      // Only a failure before the first fragment proves the whole result unsent.
      // Keep that source available to orderly teardown; partial sends stay unknown.
      if (!submitted && speakableText(command) !== null) this.output.unshift(command);
      this.fail("provider_command_failed");
    }
  }

  private rejectOverflow(command: unknown): void {
    // Failure synchronously initiates orderly stop. Retain the rejected ID for
    // that report without growing the bounded queue or retaining its payload.
    const id = asRecord(command)?._cccc_result_id;
    this.rejectedResultId = typeof id === "string" ? id : null;
    this.fail("provider_command_overflow");
  }

  observe(event: unknown): boolean {
    if (this.stopping()) return false;
    const record = asRecord(event);
    const type = record?.type;
    if (type === "session.context.appended" || type === "delegation.context.appended") {
      // This provider acknowledges ordered context ranges, not client event IDs.
      // Count matching receipts only; a receipt is not evidence of spoken output.
      const index = this.unconfirmed.findIndex((entry) => entry.type === type);
      if (index < 0) return false;
      const [slot] = this.unconfirmed.splice(index, 1);
      this.acknowledged += 1;
      const start = audioMs(record?.start_ms);
      const end = audioMs(record?.end_ms);
      this.contextAck = {
        type,
        ...(start !== undefined ? { start_ms: start } : {}),
        ...(end !== undefined ? { end_ms: end } : {}),
        ...(slot.switchRequestId ? { switch_request_id: slot.switchRequestId } : {}),
      };
      if (this.unconfirmed.length === 0) this.warned = false;
      this.scheduleAckCheck();
      return true;
    }
    const turn = asRecord(record?.turn);
    if (
      (type === "turn.created" || type === "turn.done") &&
      (turn?.role === "user" || turn?.role === "assistant")
    ) {
      const key = typeof turn.id === "string" ? turn.id : `role:${turn.role}`;
      const start = turn.start_ms;
      const startMs =
        typeof start === "number" && Number.isSafeInteger(start) && start >= 0 ? start : undefined;
      const open = this.openTurns.get(turn.role);
      if (type === "turn.created") {
        // Only a provably later start replaces an open turn; one without a range waits for its end.
        const later =
          open !== undefined &&
          open.key !== key &&
          startMs !== undefined &&
          open.startMs !== undefined &&
          startMs > open.startMs;
        if (open === undefined || later) this.openTurns.set(turn.role, { key, startMs });
        if (startMs === undefined) this.rangelessTurns.add(key);
      } else {
        let ended = this.rangelessTurns.delete(key);
        if (open?.key === key) {
          this.openTurns.delete(turn.role);
          ended = true;
        }
        // The conversation went quiet: a notification that waited for it may go out now.
        if (ended && this.openTurns.size === 0 && this.rangelessTurns.size === 0)
          this.scheduleOutput();
      }
    }
    if (type === "turn.done" && turn?.role === "assistant") {
      this.speechTurnsCompleted += 1;
      return true;
    }
    return false;
  }

  /** The host paused notification output; it resumes, in order, when the pause lifts. */
  setNotificationsPaused(paused: boolean): void {
    this.notificationsPaused = paused;
    if (!paused) this.scheduleOutput();
  }

  /**
   * A notification the host marked to wait for quiet goes out only once the latest user and
   * assistant turns have ended and output is not paused: the host booked it in a quiet moment,
   * but a turn can start before its preflight returns. Only an ended turn proves quiet; a long one
   * may simply be a user still speaking. Everything else keeps its own pace and may pass it.
   */
  private outputWaits(command: unknown): boolean {
    return (
      asRecord(command)?._cccc_wait_for_idle === true &&
      (this.notificationsPaused || this.openTurns.size > 0 || this.rangelessTurns.size > 0)
    );
  }

  /** The first output that may go now: none held by a switch or waiting for quiet. */
  private nextOutputIndex(): number {
    // One notification check at a time; while it is out or retrying, other output goes ahead.
    const checking = this.preparingOutput !== null || this.retryTimer !== null;
    return this.output.findIndex(
      (command) =>
        !this.heldBySwitch(command) &&
        !this.outputWaits(command) &&
        !(checking && this.needsCheck(command)),
    );
  }

  /** A host result is checked against the current policy right before it goes out. */
  private needsCheck(command: unknown): boolean {
    return (
      typeof asRecord(command)?._cccc_result_id === "string" && this.prepareOutput !== undefined
    );
  }

  /** A checked result that must wait again keeps its place ahead of later results. */
  private requeueResult(command: unknown): void {
    const at = this.output.findIndex((queued) => this.needsCheck(queued));
    this.output.splice(at < 0 ? this.output.length : at, 0, command);
  }

  receipt(): {
    sent: number;
    acknowledged: number;
    pending: number;
    speech_turns_completed: number;
    queued: number;
    blocked: CodexVoiceOutputStatus["blocked"];
    buffered_bytes: number;
    prepare_failures: number;
  } {
    return {
      sent: this.sent,
      acknowledged: this.acknowledged,
      pending: this.unconfirmed.length,
      speech_turns_completed: this.speechTurnsCompleted,
      ...this.outputStatus(),
      buffered_bytes: this.channel?.bufferedAmount || 0,
      prepare_failures: this.prepareFailures,
    };
  }

  outputStatus(): CodexVoiceOutputStatus {
    return {
      queued: this.output.length + (this.preparingOutput ? 1 : 0),
      blocked: this.preparingOutput
        ? "preparing"
        : this.retryTimer !== null
          ? "retrying"
          : this.output.length
            ? this.transportBlock()
            : null,
    };
  }

  unsentResultIds(): string[] {
    return [
      ...new Set(
        [
          ...[...this.output, this.preparingOutput].map(
            (command) => asRecord(command)?._cccc_result_id,
          ),
          this.rejectedResultId,
        ].filter((id): id is string => typeof id === "string"),
      ),
    ];
  }

  private scheduleOutput(): void {
    if (!this.output.length || this.stopping() || this.nextOutputIndex() < 0) return;
    if (this.transportBlock()) {
      this.waitForTransport();
      this.onStateChange();
      return;
    }
    this.clearTransportWait();
    if (this.outputTimer !== null) return;
    this.outputTimer = setTimeout(async () => {
      this.outputTimer = null;
      if (this.stopping()) return;
      if (this.transportBlock()) {
        this.scheduleOutput();
        return;
      }
      const index = this.nextOutputIndex();
      if (index < 0) return;
      const [first] = this.output.splice(index, 1);
      let text = speakableText(first)!;
      while (
        this.output.length > index &&
        sameEnvelope(first, this.output[index]) &&
        !this.outputWaits(this.output[index])
      ) {
        const next = speakableText(this.output[index])!;
        if (text.length + next.length > MAX_OUTPUT_BATCH_CHARS) break;
        // Projection fragments may split inside a word or a UTF-8 sentence.
        // Preserve the exact text rather than inserting punctuation/whitespace.
        text += next;
        this.output.splice(index, 1);
      }
      let command: unknown = { ...asRecord(first), content: [{ type: "input_text", text }] };
      const resultId = asRecord(first)?._cccc_result_id;
      const channel = this.channel;
      if (typeof resultId === "string" && this.prepareOutput) {
        this.preparingOutput = command;
        // Output already queued behind this result goes on while the check is out.
        this.scheduleOutput();
        const abort = new AbortController();
        this.prepareAbort = abort;
        let onAbort: () => void = () => {};
        const cancelled = new Promise<never>((_resolve, reject) => {
          onAbort = () => reject(new Error("Voice output preparation aborted"));
          abort.signal.addEventListener("abort", onAbort, { once: true });
        });
        this.prepareTimer = setTimeout(() => abort.abort(), OUTPUT_PREPARE_TIMEOUT_MS);
        this.onStateChange();
        try {
          // Abort requests cancellation; the race enforces the deadline even
          // if a request never settles or ignores its AbortSignal.
          const prepared = await Promise.race([
            this.prepareOutput(resultId, abort.signal),
            cancelled,
          ]);
          if (this.channel !== channel || this.stopping()) return;
          this.prepareRetries = 0;
          if (prepared === null) {
            this.preparingOutput = null;
            this.scheduleOutput();
            this.onStateChange();
            return;
          }
          if (speakableText(prepared) === null) throw new Error("invalid prepared Voice output");
          // The host's prepared text keeps the queued output's wait for a quiet moment.
          command = {
            ...asRecord(prepared),
            _cccc_result_id: resultId,
            ...(asRecord(first)?._cccc_wait_for_idle === true ? { _cccc_wait_for_idle: true } : {}),
          };
        } catch (error) {
          if (this.channel === channel && !this.stopping()) {
            this.output.unshift(command);
            this.preparingOutput = null;
            this.prepareFailures += 1;
            const retryable =
              abort.signal.aborted ||
              ["network_error", "daemon_unavailable"].includes(failureCode(error));
            if (retryable && this.prepareRetries < MAX_OUTPUT_PREPARE_RETRIES) {
              const delay = 1000 * 2 ** this.prepareRetries++;
              this.retryTimer = setTimeout(() => {
                this.retryTimer = null;
                this.scheduleOutput();
                this.onStateChange();
              }, delay);
            } else {
              // Only the preflight is retried. Never retry a provider send or
              // skip this source; stop and release positively unsent results.
              this.fail("notification_output_prepare_failed");
            }
            this.onStateChange();
          }
          return;
        } finally {
          abort.signal.removeEventListener("abort", onAbort);
          if (this.prepareTimer !== null) clearTimeout(this.prepareTimer);
          this.prepareTimer = null;
          this.prepareAbort = null;
        }
        this.preparingOutput = null;
        // Capacity may have changed while the policy request was in flight.
        if (this.transportBlock()) {
          this.output.unshift(command);
          this.scheduleOutput();
          this.onStateChange();
          return;
        }
      }
      // A switch sent meanwhile, or a turn that started during the preflight, holds this until
      // the host confirms the switch or the conversation goes quiet.
      if (this.heldBySwitch(command) || this.outputWaits(command)) {
        this.requeueResult(command);
        this.onStateChange();
        return;
      }
      this.sendNow(command);
      this.scheduleOutput();
      this.onStateChange();
    }, OUTPUT_BATCH_DELAY_MS);
  }

  private transportBlock(): "connection" | "backpressure" | null {
    if (this.readyState() !== "open") return "connection";
    return (this.channel?.bufferedAmount || 0) > MAX_BUFFERED_BYTES ? "backpressure" : null;
  }

  private waitForTransport(): void {
    if (this.transportTimer !== null || this.stopping()) return;
    this.transportTimer = setTimeout(() => {
      this.transportTimer = null;
      if (this.stopping()) return;
      if (this.transportBlock()) this.fail("provider_output_stalled");
      else this.scheduleOutput();
    }, TRANSPORT_WAIT_TIMEOUT_MS);
  }

  private clearTransportWait(): void {
    if (this.transportTimer !== null) clearTimeout(this.transportTimer);
    this.transportTimer = null;
  }

  private stopping(): boolean {
    return this.ended || this.isStopping();
  }

  private fail(code: string): void {
    if (this.stopping()) return;
    this.ended = true;
    this.onFailure(code);
  }

  private scheduleAckCheck(): void {
    if (this.ackTimer !== null) clearTimeout(this.ackTimer);
    this.ackTimer = null;
    const oldest = this.unconfirmed[0];
    if (!oldest || this.warned || this.stopping()) return;
    this.ackTimer = setTimeout(
      () => {
        this.ackTimer = null;
        if (this.stopping() || this.unconfirmed.length === 0) return;
        this.warned = true;
        // Missing receipt must not trigger replay: the provider may have received
        // and even spoken this result. Keep the call available and notify the user.
        this.onUnconfirmed();
      },
      Math.max(0, CONTEXT_ACK_TIMEOUT_MS - (Date.now() - oldest.sentAt)),
    );
  }

  close(): void {
    this.ended = true;
    if (this.ackTimer !== null) clearTimeout(this.ackTimer);
    this.ackTimer = null;
    this.unconfirmed = [];
    this.contextAck = null;
    this.switchHold = null;
    this.heldContext = [];
    this.openTurns.clear();
    this.rangelessTurns.clear();
    if (this.channel) {
      this.channel.onopen = null;
      this.channel.onmessage = null;
      this.channel.onbufferedamountlow = null;
      this.channel.onerror = null;
      this.channel.onclose = null;
      this.channel.close();
    }
    this.channel = null;
    this.pending = [];
    if (this.outputTimer !== null) clearTimeout(this.outputTimer);
    this.clearTransportWait();
    if (this.prepareTimer !== null) clearTimeout(this.prepareTimer);
    this.prepareTimer = null;
    this.prepareAbort?.abort();
    this.prepareAbort = null;
    if (this.retryTimer !== null) clearTimeout(this.retryTimer);
    this.retryTimer = null;
    this.outputTimer = null;
    this.output = [];
    this.preparingOutput = null;
    this.rejectedResultId = null;
    this.onStateChange();
  }
}
