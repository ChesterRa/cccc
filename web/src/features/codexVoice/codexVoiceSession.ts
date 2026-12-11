import {
  startCodexVoiceCall,
  stopCodexVoiceCall,
  prepareCodexVoiceNotificationOutput,
  type CodexVoiceAnalystInfo,
  type CodexVoiceCallInfo,
  type VoiceTarget,
  type VoiceTargetView,
} from "../../services/api";
import { useVoicePreferenceRevision } from "../../stores/useVoicePreferenceRevision";
import { sameVoiceTarget } from "../../stores/useVoiceTargetStore";
import type { CodexVoicePreferences } from "./codexVoicePreferences";
import type { CodexVoiceSessionCallbacks } from "./codexVoiceTypes";
import { CodexVoiceEventSocket, type CodexVoiceServerMessage } from "./codexVoiceEventSocket";
import {
  parseConfirmedTarget,
  parseSwitchNotice,
  parseTargetView,
  parseVoiceReply,
  parseVoiceSendOutcome,
  type VoiceCallLogEntry,
} from "./voiceCallLog";
import {
  applyOutputDevice,
  captureMicrophone,
  createClientSessionId,
  microphoneNeedsSecureContext,
  waitForDataChannelOpen,
  waitForIceGathering,
} from "./codexVoiceMedia";
import {
  boundedDelta,
  asRecord,
  boundedText,
  failure,
  failureCode,
  failureRecoveryOwners,
  normalizedErrorCode,
  providerTurnMessage,
  RealtimeTranscriptAccumulator,
  realtimeTranscriptUpdate,
  realtimeProviderError,
  shouldForwardProviderEvent,
  type TranscriptFrame,
} from "./codexVoiceProtocol";
import { CodexVoiceProviderChannel } from "./codexVoiceProviderChannel";
import { CodexVoicePeerMonitor } from "./codexVoicePeerMonitor";
import { GrokVoiceTransport } from "./grokVoiceTransport";

// Leave room for JSON escaping of 256-byte managed result IDs inside the
// server's 128 KiB frame limit, independently of its 1,024-ID observation limit.
const UNSENT_OUTPUT_REPORT_BATCH_SIZE = 64;

export {
  eventStreamCloseCode,
  RealtimeTranscriptAccumulator,
  realtimeTranscriptUpdate,
  shouldForwardProviderEvent,
} from "./codexVoiceProtocol";
export type { CodexVoicePhase, CodexVoiceSessionCallbacks } from "./codexVoiceTypes";

/**
 * A call from the voice entry: who it starts with, and what it reports while it runs. The agent
 * it talks to changes only when the host confirms a switch.
 */
export type VoiceEntryCall = {
  target: VoiceTarget;
  onLog: (entry: VoiceCallLogEntry) => void;
  /** A switch this page asked for was refused; the call keeps its agent. */
  onSwitchRejected: (requestId: string, reason: string) => void;
  /** The host answered a switch this page asked for, even one a newer switch has superseded. */
  onSwitchSettled: (requestId: string) => void;
  /** The host is applying a switch the user asked for by voice; it settles like a click. */
  onSwitchStarted: (requestId: string, target: VoiceTargetView) => void;
};

/** A host request id the page may echo, or nothing. */
function requestIdOf(value: unknown): string {
  return typeof value === "string" && value.length > 0 && value.length <= 256 ? value : "";
}

function wireTarget(target: VoiceTarget): VoiceTarget {
  return target.kind === "chet"
    ? { kind: "chet" }
    : { kind: "member", group_id: target.group_id, actor_id: target.actor_id };
}

export class CodexVoiceBrowserSession {
  private readonly audio: HTMLAudioElement;
  private readonly callbacks: CodexVoiceSessionCallbacks;
  private readonly preferences: CodexVoicePreferences;
  private readonly entry?: VoiceEntryCall;
  /** Switches this page asked for and the host has not answered yet. */
  private readonly switchRequests = new Map<string, VoiceTargetView>();
  /** Replies already listed, so a repeated report shows once. */
  private readonly replyIds = new Set<string>();
  private readonly clientSessionId = createClientSessionId();
  private stream: MediaStream | null = null;
  private peer: RTCPeerConnection | null = null;
  private readonly providerChannel: CodexVoiceProviderChannel | GrokVoiceTransport;
  private readonly peerMonitor = new CodexVoicePeerMonitor();
  private eventSocket: CodexVoiceEventSocket | null = null;
  private call: CodexVoiceCallInfo | null = null;
  private analyst: CodexVoiceAnalystInfo | null = null;
  private requestAbort: AbortController | null = null;
  private stopping = false;
  private readonly transcripts = new RealtimeTranscriptAccumulator();

  constructor(args: {
    audio: HTMLAudioElement;
    preferences: CodexVoicePreferences;
    callbacks: CodexVoiceSessionCallbacks;
    entry?: VoiceEntryCall;
  }) {
    this.audio = args.audio;
    this.preferences = args.preferences;
    this.callbacks = args.callbacks;
    this.entry = args.entry;
    const channelCallbacks: ConstructorParameters<typeof CodexVoiceProviderChannel> = [
      (data) => void this.handleProviderMessage(data),
      (code) => {
        console.warn("Codex Voice output failed", { code, ...this.providerChannel.receipt() });
        void this.fail(code);
      },
      () => this.stopping,
      () => {
        // Bounded transport metadata only; no source text or credentials. Keep
        // failure evidence in the browser even without a host tracing subscriber.
        console.warn("Codex Voice output unconfirmed", this.providerChannel.receipt());
        this.sendServerMessage({ type: "provider_receipt", ...this.providerChannel.receipt() });
        this.callbacks.onError("provider_context_unconfirmed");
      },
      (resultId) => {
        if (!this.sendServerMessage({ type: "notification_output_submitted", result_id: resultId }))
          void this.fail("event_stream_disconnected");
      },
      async (resultId, signal) => {
        if (!this.call || this.stopping) throw failure("event_stream_disconnected");
        const response = await prepareCodexVoiceNotificationOutput(
          this.call.generation,
          resultId,
          signal,
        );
        if (!response.ok) throw failure(response.error.code);
        return response.result.message;
      },
      () => {
        this.callbacks.onOutputStatus?.(this.providerChannel.outputStatus());
        this.sendServerMessage({ type: "provider_receipt", ...this.providerChannel.receipt() });
      },
    ];
    this.providerChannel =
      args.preferences.provider === "grok"
        ? new GrokVoiceTransport(
            channelCallbacks,
            (speaking) => {
              if (!this.stopping) this.callbacks.onPhase(speaking ? "speaking" : "listening");
            },
            (blocked) => {
              if (!this.stopping) this.callbacks.onPlaybackBlocked(blocked);
            },
          )
        : new CodexVoiceProviderChannel(...channelCallbacks);
  }

  async start(): Promise<void> {
    this.callbacks.onPhase("preparing");
    try {
      if (microphoneNeedsSecureContext()) throw failure("microphone_secure_context_required");
      if (!navigator.mediaDevices?.getUserMedia) {
        throw failure("microphone_unsupported");
      }
      if (
        !(this.providerChannel instanceof GrokVoiceTransport) &&
        typeof RTCPeerConnection === "undefined"
      ) {
        throw failure("webrtc_unsupported");
      }
      if (this.providerChannel instanceof GrokVoiceTransport)
        this.providerChannel.prepareAudio(this.audio);
      await applyOutputDevice(this.audio, this.preferences.outputDeviceId);
      if (this.stopping) return;
      const stream = await captureMicrophone(this.preferences.inputDeviceId);
      if (this.stopping) {
        for (const track of stream.getTracks()) track.stop();
        return;
      }
      this.stream = stream;

      let offerSdp: string | undefined;
      if (!(this.providerChannel instanceof GrokVoiceTransport)) {
        const peer = new RTCPeerConnection();
        this.peer = peer;
        this.peerMonitor.bind({
          peer,
          audio: this.audio,
          resumeAudio: () => this.resumeAudio(),
          onPhase: (phase) => this.callbacks.onPhase(phase),
          onFailure: (code) => void this.fail(code),
          isStopping: () => this.stopping,
        });
        for (const track of this.stream.getAudioTracks()) peer.addTrack(track, this.stream);
        const dataChannel = peer.createDataChannel("oai-events");
        this.providerChannel.bind(dataChannel);

        const offer = await peer.createOffer();
        if (this.stopping) return;
        await peer.setLocalDescription(offer);
        if (this.stopping) return;
        await waitForIceGathering(peer);
        if (this.stopping) return;
        offerSdp = peer.localDescription?.sdp;
        if (!offerSdp?.trim()) throw failure("webrtc_offer_failed");
      }

      this.callbacks.onPhase("connecting");
      const requestAbort = new AbortController();
      this.requestAbort = requestAbort;
      const response = await startCodexVoiceCall({
        clientSessionId: this.clientSessionId,
        offerSdp,
        ...(this.preferences.provider ? { provider: this.preferences.provider } : {}),
        ...(this.entry ? { target: wireTarget(this.entry.target) } : {}),
        voice: this.preferences.voice,
        signal: requestAbort.signal,
      });
      this.requestAbort = null;
      if (!response.ok) throw failure(response.error.code, response.error.details);
      if (this.stopping) {
        // Abort can lose to a completed HTTP response. Release only this
        // generation; it must not occupy the lease or stop a newer call.
        const stopped = await stopCodexVoiceCall(response.result.call.generation);
        if (!stopped.ok) throw failure(stopped.error.code);
        return;
      }
      this.call = response.result.call;
      // The voice entry's call must come back as an assistant call with the agent it asked for.
      if (
        this.entry &&
        (this.call.mode !== "assistant" ||
          !parseConfirmedTarget(this.call.target, this.call.target_revision) ||
          !sameVoiceTarget(this.call.target!, this.entry.target))
      )
        throw failure("invalid_server_event");
      this.transcripts.bindCall(this.call.generation, this.call.mode === "assistant");
      this.analyst = response.result.analyst;
      this.callbacks.onCall(this.call);
      this.callbacks.onAnalyst(this.analyst);

      const eventSocket = new CodexVoiceEventSocket(
        this.call,
        (message) => this.handleServerMessage(message),
        (code) => void this.fail(code),
        () => this.stopping,
        (reason) => {
          this.callbacks.onEnded?.(reason);
          void this.stop({ notifyHost: false });
        },
      );
      this.eventSocket = eventSocket;
      await eventSocket.connect();
      if (this.stopping) return;
      if (this.providerChannel instanceof GrokVoiceTransport) {
        if (!response.result.provider_connection)
          throw failure("grok_voice_connection_unavailable");
        await this.providerChannel.connect(response.result.provider_connection, stream);
      } else if (this.peer) {
        await this.peer.setRemoteDescription({ type: "answer", sdp: response.result.answer_sdp });
        if (this.stopping) return;
        await waitForDataChannelOpen(this.peer, () => this.providerChannel.readyState());
        // The voice is really connected: the host may now open this agent's notifications.
        if (this.entry && !this.stopping) this.sendServerMessage({ type: "media_ready" });
      }
      if (this.stopping) return;
      this.callbacks.onPhase("listening");
    } catch (error) {
      // A cancelled startup is finished. Rejecting it later would let its
      // controller failure handler interfere with a newly started call.
      if (this.stopping) return;
      const recoveryOwners = failureRecoveryOwners(error);
      if (recoveryOwners.length)
        this.callbacks.onError(failureCode(error), undefined, recoveryOwners);
      else this.callbacks.onError(failureCode(error));
      this.callbacks.onPhase("failed");
      await this.stop({ notifyPhase: false });
      throw error;
    }
  }

  audioPreferences() {
    return {
      inputDeviceId: this.preferences.inputDeviceId,
      outputDeviceId: this.preferences.outputDeviceId,
    };
  }

  /**
   * Takes the global Chet's snapshot while this call has no Chet of its own: it started with a
   * member and no request has attached Chet yet. Chet's console and alerts follow it; the call,
   * its phase and its agent stay as they are.
   */
  adoptUnboundAnalyst(analyst: CodexVoiceAnalystInfo | null): boolean {
    if (!this.entry || !this.call || this.stopping || this.call.analyst_generation) return false;
    this.analyst = analyst;
    this.callbacks.onAnalyst(analyst);
    return true;
  }

  updateAnalystSnapshot(analyst: CodexVoiceAnalystInfo): void {
    if (this.stopping || this.analyst?.generation !== analyst.generation) return;
    this.analyst = analyst;
    this.callbacks.onAnalyst(analyst);
  }

  cancelInvestigation(): boolean {
    return this.sendServerMessage({ type: "cancel_current" });
  }

  setMicrophoneMuted(muted: boolean): boolean {
    const tracks = this.stream?.getAudioTracks() || [];
    if (tracks.length === 0) return false;
    for (const track of tracks) track.enabled = !muted;
    return true;
  }

  async resumeAudio(): Promise<boolean> {
    if (this.stopping) return false;
    if (this.providerChannel instanceof GrokVoiceTransport)
      return this.providerChannel.resumeAudio();
    try {
      await this.audio.play();
      if (this.stopping) return false;
      this.callbacks.onPlaybackBlocked(false);
      return true;
    } catch {
      if (!this.stopping) this.callbacks.onPlaybackBlocked(true);
      return false;
    }
  }

  async stop(options: { notifyPhase?: boolean; notifyHost?: boolean } = {}): Promise<void> {
    if (this.stopping) return;
    this.stopping = true;
    if (options.notifyPhase !== false) this.callbacks.onPhase("stopping");
    this.requestAbort?.abort();
    this.requestAbort = null;
    this.peerMonitor.close();

    const call = this.call;
    const unsent = this.providerChannel.unsentResultIds();
    for (let i = 0; i < unsent.length; i += UNSENT_OUTPUT_REPORT_BATCH_SIZE) {
      this.sendServerMessage({
        type: "notification_output_not_submitted",
        result_ids: unsent.slice(i, i + UNSENT_OUTPUT_REPORT_BATCH_SIZE),
      });
    }
    this.sendServerMessage({ type: "provider_receipt", ...this.providerChannel.receipt() });
    // Turns cut off by the end still belong in history, marked as unfinished.
    this.sendTranscripts(this.transcripts.takeUnfinished());
    this.sendServerMessage({ type: "stop" });
    this.eventSocket?.close();
    this.eventSocket = null;
    if (this.transcripts.abandonOffered())
      this.callbacks.onConversation?.(this.transcripts.history());
    this.providerChannel.close();
    this.peer?.close();
    this.peer = null;
    for (const track of this.stream?.getTracks() || []) track.stop();
    this.stream = null;
    this.audio.pause();
    this.audio.srcObject = null;
    this.callbacks.onPlaybackBlocked(false);
    this.call = null;
    this.callbacks.onCall(null);

    if (call && options.notifyHost !== false) {
      const response = await stopCodexVoiceCall(call.generation);
      if (!response.ok) this.callbacks.onError(response.error.code);
    }
    if (options.notifyPhase !== false) this.callbacks.onPhase("idle");
  }

  private handleServerMessage(message: CodexVoiceServerMessage): void {
    if (this.stopping) return;
    switch (message.type) {
      case "ready": {
        const attachedCall = message.call as CodexVoiceCallInfo | undefined;
        if (this.entry) {
          // The voice entry's call attaches with a complete snapshot: connected, with a confirmed
          // agent. Within one revision the agent cannot change.
          const confirmed = parseConfirmedTarget(
            attachedCall?.target,
            attachedCall?.target_revision,
          );
          const shown = this.call?.target;
          if (
            attachedCall?.mode !== "assistant" ||
            attachedCall.generation !== this.call?.generation ||
            attachedCall.connected !== true ||
            !confirmed ||
            (confirmed.revision === this.call?.target_revision &&
              shown &&
              !sameVoiceTarget(confirmed.target, shown))
          ) {
            void this.fail("invalid_server_event");
            break;
          }
        }
        if (
          this.call &&
          attachedCall?.generation === this.call.generation &&
          typeof attachedCall.connected === "boolean"
        ) {
          // HTTP creates an unattached call; the control socket confirms its
          // attachment. Publish it so manual inputs retain this call's scope. A newer revision
          // than the page holds is taken whole; an older one only confirms the attachment.
          const confirmed = this.entry
            ? parseConfirmedTarget(attachedCall.target, attachedCall.target_revision)
            : null;
          this.call =
            confirmed && confirmed.revision > (this.call.target_revision ?? -1)
              ? {
                  ...this.call,
                  ...attachedCall,
                  target: confirmed.target,
                  target_revision: confirmed.revision,
                }
              : { ...this.call, connected: attachedCall.connected };
          this.callbacks.onCall(this.call);
        }
        break;
      }
      case "notification_status":
        this.callbacks.onNotificationPaused?.(message.paused === true);
        if (this.providerChannel instanceof CodexVoiceProviderChannel)
          this.providerChannel.setNotificationsPaused(message.paused === true);
        break;
      case "transcript_receipt":
        if (typeof message.id === "string" && this.transcripts.receipt(message.id, message.result))
          this.callbacks.onConversation?.(this.transcripts.history());
        break;
      case "provider_command": {
        // A switch's context goes out now or not at all; the host keeps the agent when it did not.
        const switchRequestId = requestIdOf(message.switch_request_id);
        if (switchRequestId) {
          const sent =
            this.providerChannel instanceof CodexVoiceProviderChannel &&
            this.providerChannel.sendSwitchContext(message.message, switchRequestId);
          if (!sent)
            this.sendServerMessage({
              type: "provider_receipt",
              ...this.providerChannel.receipt(),
              switch_not_sent: switchRequestId,
            });
          break;
        }
        const resultId = typeof message.result_id === "string" ? message.result_id : undefined;
        if (this.providerChannel instanceof CodexVoiceProviderChannel)
          this.providerChannel.send(message.message, resultId, message.wait_for_idle === true);
        else this.providerChannel.send(message.message, resultId);
        break;
      }
      case "analyst_queued":
        if (this.analyst?.structured) {
          // Queued work is cancellable, but it has no provider-start receipt yet.
          this.analyst = { ...this.analyst, phase: "working" };
          this.callbacks.onAnalyst(this.analyst);
        }
        break;
      case "analyst_working":
        this.callbacks.onAnalystProgress("");
        this.callbacks.onAnalystResult("");
        if (this.analyst) {
          this.analyst = {
            ...this.analyst,
            // A working terminal Runtime has its TUI. A managed one keeps what the
            // host reported: some also have their native terminal.
            tui_ready: this.analyst.tui_ready || !this.analyst.structured,
            phase: "working",
            warning: "",
          };
          this.callbacks.onAnalyst(this.analyst);
        }
        break;
      case "analyst_progress":
        this.callbacks.onAnalystProgress(boundedDelta(message.text));
        break;
      case "analyst_result":
        {
          const result = boundedText(message.text) || "";
          this.callbacks.onAnalystResult(result);
          if (this.analyst) {
            this.analyst = { ...this.analyst, phase: "ready", last_result: result };
            this.callbacks.onAnalyst(this.analyst);
          }
        }
        break;
      case "analyst_terminal":
        if (this.analyst) {
          this.analyst = { ...this.analyst, phase: "ready" };
          this.callbacks.onAnalyst(this.analyst);
        }
        break;
      case "analyst_cancelling":
        break;
      case "error": {
        const code = normalizedErrorCode(message.code) || "unknown";
        // These two replies come from cancelling Chet over the call's control socket.
        if (code === "analyst_not_working" || code === "cancel_failed") {
          this.callbacks.onAnalystError?.(code);
        } else {
          this.callbacks.onError(code);
        }
        break;
      }
      case "relay_outcome": {
        const entry = this.entry ? parseVoiceSendOutcome(message) : null;
        if (entry) this.entry?.onLog(entry);
        break;
      }
      case "switch_notice": {
        const entry = this.entry ? parseSwitchNotice(message) : null;
        if (entry) this.entry?.onLog(entry);
        break;
      }
      case "reply_received": {
        const reply = this.entry ? parseVoiceReply(message) : null;
        if (!reply || this.replyIds.has(reply.id)) break;
        this.replyIds.add(reply.id);
        this.entry?.onLog(reply.entry);
        break;
      }
      case "target_changed":
      case "call_updated":
        this.applyConfirmedCall(message, message.type === "target_changed");
        break;
      case "preferences_changed": {
        const revision = message.revision;
        if (typeof revision === "number" && Number.isSafeInteger(revision) && revision >= 0)
          useVoicePreferenceRevision.getState().announce(revision);
        break;
      }
      case "target_switching": {
        const requestId = requestIdOf(message.request_id);
        const target = parseTargetView(message.target);
        if (!this.entry || !requestId || !target || this.switchRequests.has(requestId)) break;
        this.switchRequests.set(requestId, target);
        this.entry.onSwitchStarted(requestId, target);
        break;
      }
      case "target_rejected": {
        const requestId = typeof message.request_id === "string" ? message.request_id : "";
        const target = this.switchRequests.get(requestId);
        // Only the picker asks for a switch, so the page answers only the requests it sent.
        if (!this.entry || !target) break;
        this.switchRequests.delete(requestId);
        const reason = normalizedErrorCode(message.reason) || "unknown";
        this.entry.onSwitchRejected(requestId, reason);
        this.entry.onLog({ kind: "switch_failed", target, reason });
        break;
      }
      case "heartbeat":
        break;
      default:
        break;
    }
  }

  private async handleProviderMessage(data: unknown): Promise<void> {
    let text: string;
    if (typeof data === "string") text = data;
    else if (data instanceof Blob) {
      // RTC channels default to ArrayBuffer; Grok's WebSocket exposes binary
      // frames as Blob, while its JSON events use text frames. A transport that
      // supplies JSON as Blob must preserve arrival order across this decode.
      text = await data.text();
    } else if (data instanceof ArrayBuffer) text = new TextDecoder().decode(data);
    else return;
    // Blob decoding can finish after orderly stop. A late event must not
    // overwrite the stopped/failed call's status or the next call's UI.
    if (this.stopping) return;
    let event: unknown;
    try {
      event = JSON.parse(text);
    } catch {
      return;
    }
    const provider = this.preferences.provider || "codex";
    const delegation = shouldForwardProviderEvent(event, provider);
    if (this.providerChannel.observe(event)) {
      const ack =
        this.providerChannel instanceof CodexVoiceProviderChannel
          ? this.providerChannel.takeContextAck()
          : null;
      this.sendServerMessage({
        type: "provider_receipt",
        ...this.providerChannel.receipt(),
        ...(ack ? { context_ack: ack } : {}),
      });
    }
    if (this.stopping) return;
    // In the provider's order, and ahead of the turn's final transcript.
    const turn = this.entry && provider === "codex" ? providerTurnMessage(event) : null;
    if (turn) this.sendServerMessage(turn);
    this.transcripts.observeTurn(event);
    if (provider === "grok") {
      const value = asRecord(event);
      if (value?.type === "response.done") {
        const id = asRecord(value.response)?.id;
        if (typeof id === "string") this.transcripts.completeTurn(id);
        this.callbacks.onConversation?.(this.transcripts.history());
        if (
          this.providerChannel instanceof GrokVoiceTransport &&
          !this.providerChannel.isPlaying() &&
          !this.providerChannel.isResponding()
        )
          this.callbacks.onPhase("listening");
      }
      if (value?.type === "input_audio_buffer.speech_started") this.callbacks.onPhase("listening");
      if (value?.type === "input_audio_buffer.speech_stopped" || value?.type === "response.created")
        this.callbacks.onPhase("responding");
    }
    const transcript = realtimeTranscriptUpdate(event, provider);
    if (!transcript && provider === "codex") {
      const value = asRecord(event);
      const turn = asRecord(value?.turn);
      if (value?.type === "turn.done" && turn?.role === "assistant") {
        const current = this.transcripts.completeTurn(
          typeof turn.id === "string" ? turn.id : undefined,
          "assistant",
        );
        this.callbacks.onConversation?.(this.transcripts.history());
        if (current) this.callbacks.onPhase("listening");
      }
    }
    if (transcript) {
      const accumulatedText = this.transcripts.apply(transcript);
      this.callbacks.onConversation?.(this.transcripts.history());
      if (transcript.role === "user") {
        this.callbacks.onUserTranscript(accumulatedText);
        if (provider === "codex" && transcript.final) this.callbacks.onPhase("responding");
      } else {
        this.callbacks.onAssistantTranscript(accumulatedText);
        if (provider === "codex")
          this.callbacks.onPhase(transcript.final ? "listening" : "speaking");
      }
    }
    this.sendTranscripts(this.transcripts.takeFinished());
    if (delegation) {
      const value = asRecord(event);
      const id = provider === "grok" ? value?.call_id : asRecord(value?.item)?.id;
      const key =
        typeof id === "string" && id.length > 0 && id.length <= 256
          ? `${provider}:${id}`
          : undefined;
      this.sendServerMessage({
        type: "provider_event",
        event,
        // What is relayed is the finished turn's own words. Chet may also get the call's bounded
        // excerpt, so it goes along while Chet is the confirmed agent, or when the call has no
        // voice entry; the host keeps it only for a call that stayed with Chet alone. A member's
        // delegation never carries it.
        ...(!this.entry || this.call?.target?.kind === "chet"
          ? { context: this.transcripts.handoffContext(key) }
          : {}),
      });
    }
    const providerError = realtimeProviderError(event);
    if (providerError && !this.stopping) {
      const { message: _message, ...diagnostic } = providerError;
      // Provider explanations can echo input or connection credentials.
      console.warn("Realtime Voice provider error", diagnostic);
      this.sendServerMessage({ type: "provider_error", error: diagnostic });
      await this.fail("provider_error", providerError.code || undefined);
    }
  }

  /** The host confirmed a switch: context held behind it may go to the provider. */
  private releaseProviderSwitch(requestId: string): void {
    if (this.providerChannel instanceof CodexVoiceProviderChannel)
      this.providerChannel.releaseSwitch(requestId);
  }

  private sendServerMessage(message: unknown): boolean {
    return this.eventSocket?.send(message) || false;
  }

  /**
   * Asks the host to switch the agent this call talks to. The call changes only when the host
   * confirms; returns the request's id, or null when it could not be sent.
   */
  switchTarget(target: VoiceTargetView): string | null {
    if (!this.entry || !this.call || this.stopping) return null;
    const requestId = createClientSessionId();
    const sent = this.sendServerMessage({
      type: "switch_target",
      target: wireTarget(target),
      request_id: requestId,
    });
    if (!sent) return null;
    this.switchRequests.set(requestId, target);
    return requestId;
  }

  /** Takes the host's confirmed call; target revisions only move forward. */
  private applyConfirmedCall(message: CodexVoiceServerMessage, switched: boolean): void {
    if (!this.entry || !this.call) return;
    const next = message.call as CodexVoiceCallInfo | undefined;
    if (!next || next.generation !== this.call.generation) return;
    const confirmed = parseConfirmedTarget(next.target, next.target_revision);
    // Like the attachment: a connected assistant call with a confirmed agent, or nothing.
    if (!confirmed || next.mode !== "assistant" || next.connected !== true) {
      void this.fail("invalid_server_event");
      return;
    }
    const requestId = typeof message.request_id === "string" ? message.request_id : "";
    // Only a switch's own answer settles it; an ordinary call update leaves it pending.
    if (switched && requestId && this.switchRequests.delete(requestId))
      this.entry.onSwitchSettled(requestId);
    const shown = this.call.target_revision ?? -1;
    // A late answer to an earlier click must not cover a newer switch.
    if (confirmed.revision < shown) return;
    const previous = this.call.target;
    if (confirmed.revision === shown && previous && !sameVoiceTarget(confirmed.target, previous)) {
      void this.fail("invalid_server_event");
      return;
    }
    // Stopping Chet detaches it from the call; the call, its microphone and its agent stay.
    const detached = Boolean(this.call.analyst_generation) && next.analyst_generation === null;
    this.call = {
      ...this.call,
      ...next,
      target: confirmed.target,
      target_revision: confirmed.revision,
    };
    this.callbacks.onCall(this.call);
    // Only now, with the host's new agent applied, may context held behind its switch go out; a
    // switch that reached the provider stands only on a newer revision.
    if (switched && requestId && confirmed.revision > shown) this.releaseProviderSwitch(requestId);
    // Chet may attach to the call later, when it is first handed a request; the host sends its
    // full snapshot with that update, so its approvals and work show from then on.
    const analyst = message.analyst as CodexVoiceAnalystInfo | undefined;
    if (detached) {
      this.analyst = null;
      this.callbacks.onAnalyst(null);
    } else if (analyst?.generation && analyst.generation === this.call.analyst_generation) {
      this.analyst = analyst;
      this.callbacks.onAnalyst(analyst);
    }
    if (
      switched &&
      confirmed.revision > shown &&
      !(previous && sameVoiceTarget(previous, confirmed.target))
    )
      this.entry.onLog({ kind: "switched", target: confirmed.target });
  }

  /** Offers turns to Chet history; one the socket cannot take was never sent. */
  private sendTranscripts(frames: TranscriptFrame[]): void {
    if (!frames.length) return;
    for (const frame of frames) {
      if (!this.sendServerMessage(frame)) this.transcripts.receipt(frame.id, "not_saved");
    }
    this.callbacks.onConversation?.(this.transcripts.history());
  }

  private async fail(code: string, providerCode?: string): Promise<void> {
    if (this.stopping) return;
    if (code !== "provider_error") {
      console.warn("Codex Voice session connection failed", {
        code: normalizedErrorCode(code) || "unknown",
        generation: this.call?.generation,
        time_unix_ms: Date.now(),
        page_state: globalThis.document?.visibilityState,
        peer_state: this.peer?.connectionState,
        ice_state: this.peer?.iceConnectionState,
      });
    }
    this.callbacks.onError(normalizedErrorCode(code) || "unknown", providerCode);
    this.callbacks.onPhase("failed");
    await this.stop({ notifyPhase: false });
  }
}
