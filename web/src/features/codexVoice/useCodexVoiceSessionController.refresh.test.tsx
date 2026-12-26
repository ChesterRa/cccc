// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { CodexVoiceAnalystModal } from "../../components/modals/CodexVoiceAnalystModal";
import { useCodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { chetConversationStub, chetPanelSettingsProps } from "../chet/chetTestSupport";

const fixture = vi.hoisted(() => ({
  active: vi.fn(),
  cancel: vi.fn(),
  control: vi.fn(),
  reset: vi.fn(),
  sessions: [] as Array<{
    callbacks: {
      onPhase(value: string): void;
      onCall(value: unknown): void;
      onAnalystError(code: string): void;
      onError(code: string, providerCode?: string, recoveryOwners?: string[]): void;
      onAnalyst(value: unknown): void;
    };
    cancel: () => boolean;
  }>,
  t: (key: string) => key,
}));
vi.mock("../../services/api/chet", async (original) => ({
  ...(await original<typeof import("../../services/api/chet")>()),
  fetchChetUnattended: vi.fn(async () => ({ ok: true, result: { enabled: false, since: null } })),
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: fixture.t }) }));
vi.mock("../../services/api", () => ({
  fetchActiveCodexVoiceCall: fixture.active,
  cancelCodexVoiceAnalyst: fixture.cancel,
  resetCodexVoiceAnalyst: fixture.reset,
  stopCodexVoiceCall: vi.fn(),
}));
vi.mock("../../services/api/codexVoice", () => ({
  fetchActiveCodexVoiceCall: fixture.active,
  controlCodexVoiceAnalyst: fixture.control,
}));
vi.mock("./CodexVoiceMessageSources", () => ({ CodexVoiceMessageSources: () => null }));
vi.mock("./VoiceAnalystTerminal", () => ({ VoiceAnalystTerminal: () => null }));
vi.mock("./codexVoiceSession", () => ({
  CodexVoiceBrowserSession: class {
    options: (typeof fixture.sessions)[number];
    constructor(options: (typeof fixture.sessions)[number]) {
      this.options = { ...options, cancel: vi.fn(() => true) };
      fixture.sessions.push(this.options);
    }
    async start() {
      this.options.callbacks.onPhase("listening");
      this.options.callbacks.onCall({ generation: "owned", analyst_generation: "analyst" });
    }
    async stop() {
      this.options.callbacks.onCall(null);
      this.options.callbacks.onPhase("idle");
    }
    cancelInvestigation() {
      return this.options.cancel();
    }
    updateAnalystSnapshot(value: unknown) {
      this.options.callbacks.onAnalyst(value);
    }
    audioPreferences() {
      return null;
    }
  },
}));

function snapshot(
  result = "last result",
  structured = false,
  phase: "working" | "ready" = "working",
) {
  return {
    ok: true as const,
    result: {
      call: null,
      analyst: {
        generation: "analyst",
        structured,
        tui_ready: !structured,
        phase,
        last_result: result,
        warning: "",
      },
      voices: ["cove"],
      readiness: {
        analyst_runtime: structured ? "copilot" : "codex",
        analyst_runtime_available: true,
        realtime_credentials_available: true,
      },
    },
  };
}
const failure = { ok: false, error: { code: "NETWORK_ERROR", message: "fixture read failed" } };
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

it("uses the selected service's prerequisites and catalog without borrowing the Codex login", async () => {
  const base = snapshot();
  fixture.active.mockResolvedValue({
    ...base,
    result: {
      ...base.result,
      providers: [
        {
          id: "codex",
          voices: ["cove"],
          default_voice: "cove",
          credentials_available: true,
          native_runtime_available: true,
        },
        {
          id: "grok",
          voices: ["eve", "ara"],
          default_voice: "eve",
          credentials_available: false,
          native_runtime_available: true,
        },
      ],
    },
  });
  await act(async () => root.render(<App />));
  await act(async () => current.updatePreferences({ provider: "grok" }));
  expect(current.supportedVoices).toEqual(["eve", "ara"]);
  expect(current.readiness).toMatchObject({
    realtime_provider: "grok",
    realtime_credentials_available: false,
  });
  await act(async () => current.start());
  expect(current.error).toBe("codexVoiceGrokLoginRequired");
  expect(fixture.sessions).toHaveLength(0);
  await act(async () => current.updatePreferences({ provider: "codex" }));
  expect(current.readiness?.realtime_credentials_available).toBe(true);
});
let host: HTMLDivElement;
let root: Root;
let current!: ReturnType<typeof useCodexVoiceSessionController>;
function App() {
  current = useCodexVoiceSessionController();
  return (
    <>
      <audio ref={current.audioRef} />
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={current}
        onClose={() => {}}
      />
    </>
  );
}
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  fixture.active.mockReset().mockResolvedValue(snapshot());
  fixture.cancel.mockReset().mockResolvedValue({ ok: true, result: { cancelled: true } });
  fixture.control.mockReset();
  fixture.reset.mockReset();
  fixture.sessions.length = 0;
  vi.stubGlobal("matchMedia", () => ({
    matches: true,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  }));
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});
const mount = () => act(async () => root.render(<App />));

it("keeps process recovery tied to its call error and out of the Chet console", async () => {
  await mount();
  await act(async () => current.start());
  const callbacks = fixture.sessions[0].callbacks;
  await act(async () => callbacks.onError("codex_voice_recovery_pending", undefined, ["web"]));
  expect(current.error).toBe("codexVoiceRecoveryRecordsPending");
  expect(current.recoveryOwners).toEqual(["web"]);
  expect(host.textContent).not.toContain("codexVoiceRecoveryRecordsPending");
  expect(host.textContent).not.toContain("codexVoiceReviewRecoveryRecords");
  await act(async () => callbacks.onError("provider_error"));
  expect(current.recoveryOwners).toEqual([]);
  expect(host.textContent).not.toContain("codexVoiceReviewRecoveryRecords");
  await act(async () => callbacks.onError("codex_voice_recovery_pending", undefined, ["daemon"]));
  await act(async () => current.clearError());
  expect(current.recoveryOwners).toEqual([]);
});

it("uses the host voice catalog and default without starting a call", async () => {
  const response = snapshot();
  fixture.active.mockResolvedValue({
    ...response,
    result: { ...response.result, voices: ["aube", "himari"], default_voice: "aube" },
  });
  await mount();
  expect(current.supportedVoices).toEqual(["aube", "himari"]);
  expect(current.preferences.voice).toBe("aube");
  await act(async () => current.updatePreferences({ voice: "himari" }));
  await act(async () => current.refresh(false));
  expect(current.preferences.voice).toBe("himari");
  expect(fixture.sessions).toHaveLength(0);
});

it("reports an initial status read failure without inventing an execution error or terminal action", async () => {
  fixture.active.mockResolvedValue(failure);
  await mount();
  expect(current.error).toBe("");
  expect(current.refreshError).toBe("codexVoiceStatusUnavailable");
  expect(host.textContent).toContain("codexVoiceStatusUnavailable");
  expect(host.querySelector("[data-codex-voice-status-read] button")).not.toBeNull();
  expect(host.querySelector('[role="alert"]')).toBeNull();
  expect(fixture.sessions).toHaveLength(0);
});

it("retains a snapshot on a failed read and clears only that failure after recovery", async () => {
  await mount();
  fixture.active.mockResolvedValue(failure);
  await act(async () => current.refresh(false));
  expect(current.analyst?.last_result).toBe("last result");
  expect(current.error).toBe("");
  expect(current.refreshError).toBe("codexVoiceStatusStale");
  fixture.active.mockResolvedValue(snapshot("recovered"));
  await act(async () => current.refresh(false));
  expect(current.analyst?.last_result).toBe("recovered");
  expect(current.refreshError).toBe("");
});

it("keeps Chet control errors across call errors and status refreshes", async () => {
  await mount();
  fixture.cancel.mockResolvedValue({
    ok: false,
    error: { code: "analyst_turn_failed", message: "fixture cancel failed" },
  });
  await act(async () => current.cancelInvestigation());
  expect(current.analystError).toBe("codexVoiceErrors.analyst_turn_failed");
  expect(current.error).toBe("");
  await act(async () => current.refresh(false));
  expect(current.analystError).toBe("codexVoiceErrors.analyst_turn_failed");

  await act(async () => current.start());
  const callbacks = fixture.sessions[0].callbacks;
  await act(async () => callbacks.onError("event_stream_disconnected"));
  expect(current.error).toBe("codexVoiceErrors.event_stream_disconnected");
  expect(current.analystError).toBe("codexVoiceErrors.analyst_turn_failed");
  await act(async () => callbacks.onAnalystError("cancel_failed"));
  expect(current.analystError).toBe("codexVoiceErrors.cancel_failed");
  expect(current.error).toBe("codexVoiceErrors.event_stream_disconnected");
  await act(async () => current.clearError());
  expect(current.error).toBe("");
  expect(current.analystError).toBe("codexVoiceErrors.cancel_failed");
  await act(async () => current.clearAnalystError());
  expect(current.analystError).toBe("");
});

it("publishes slow reads during continuous focus and coalesces one subsequent read", async () => {
  let concurrent = 0;
  let maximum = 0;
  let reads = 0;
  fixture.active.mockImplementation(
    () =>
      new Promise((resolve) => {
        concurrent += 1;
        maximum = Math.max(maximum, concurrent);
        const result = snapshot(`snapshot ${++reads}`, false, "ready");
        setTimeout(() => {
          concurrent -= 1;
          resolve(result);
        }, 2500);
      }),
  );
  await mount();
  await act(async () => {
    for (let i = 0; i < 2; i++) {
      await vi.advanceTimersByTimeAsync(1000);
      window.dispatchEvent(new Event("focus"));
      document.dispatchEvent(new Event("visibilitychange"));
    }
    await vi.advanceTimersByTimeAsync(500);
  });
  expect(current.analyst?.last_result).toBe("snapshot 1");
  expect(fixture.active).toHaveBeenCalledTimes(2);
  expect(maximum).toBe(1);
  await act(async () => vi.advanceTimersByTimeAsync(2500));
  expect(current.analyst?.last_result).toBe("snapshot 2");
  expect(fixture.active).toHaveBeenCalledTimes(2);
});

it("retires a queued refresh when a call starts and never reads over its owned socket", async () => {
  await mount();
  const pending = deferred<ReturnType<typeof snapshot>>();
  fixture.active.mockReturnValue(pending.promise);
  await act(async () => {
    void current.refresh(false);
    window.dispatchEvent(new Event("focus"));
  });
  await act(async () => current.start());
  expect(current.owned).toBe(true);
  await act(async () => {
    pending.resolve(snapshot("obsolete"));
  });
  expect(current.analyst?.last_result).toBe("last result");
  expect(fixture.active).toHaveBeenCalledTimes(2);
  await act(async () => {
    await current.refresh(false);
    await current.cancelInvestigation();
    window.dispatchEvent(new Event("focus"));
    await vi.advanceTimersByTimeAsync(6000);
  });
  expect(fixture.active).toHaveBeenCalledTimes(2);
  expect(fixture.sessions[0].cancel).toHaveBeenCalledOnce();
});

it("retires pending reads and their queued follow-up when an investigation is cancelled", async () => {
  await mount();
  const pending = deferred<ReturnType<typeof snapshot>>();
  fixture.active.mockReturnValue(pending.promise);
  await act(async () => {
    void current.refresh(false);
    window.dispatchEvent(new Event("focus"));
  });
  await act(async () => current.cancelInvestigation());
  await act(async () => pending.resolve(snapshot("obsolete cancellation snapshot")));
  expect(current.analyst?.last_result).toBe("last result");
  expect(fixture.active).toHaveBeenCalledTimes(2);
  expect(fixture.cancel).toHaveBeenCalledWith("analyst");
});

it("shares the same in-flight read when scheduled polling coincides with a focus refresh", async () => {
  await mount();
  const pending = deferred<ReturnType<typeof snapshot>>();
  fixture.active.mockReturnValueOnce(pending.promise);
  await act(async () => {
    window.dispatchEvent(new Event("focus"));
  });
  await act(async () => vi.advanceTimersByTimeAsync(1500));
  expect(fixture.active).toHaveBeenCalledTimes(2);
  fixture.active.mockResolvedValue(snapshot("latest"));
  await act(async () => pending.resolve(snapshot("slow snapshot")));
  expect(fixture.active).toHaveBeenCalledTimes(3);
  expect(current.analyst?.last_result).toBe("latest");
});

it("keeps an ACP status read failure in one place while the last result remains available", async () => {
  fixture.active.mockResolvedValue(snapshot("ACP last result", true));
  await mount();
  await act(async () =>
    [...host.querySelectorAll("button")]
      .find((b) => b.textContent === "codexVoiceShowAnalyst")!
      .click(),
  );
  fixture.active.mockResolvedValue(failure);
  await act(async () => {
    await current.refresh(false);
    await vi.advanceTimersByTimeAsync(5000);
  });
  expect(current.error).toBe("");
  expect(host.querySelectorAll("[data-codex-voice-status-read]")).toHaveLength(1);
  expect(host.querySelectorAll("[data-acp-snapshot-stale]")).toHaveLength(0);
  expect(host.textContent).toContain("ACP last result");
});

it("keeps the ACP console's independent freshness hint during an owned call", async () => {
  fixture.active.mockResolvedValue(snapshot("ACP last result", true));
  await mount();
  await act(async () => current.start());
  await act(async () =>
    [...host.querySelectorAll("button")]
      .find((b) => b.textContent === "codexVoiceShowAnalyst")!
      .click(),
  );
  fixture.active.mockResolvedValue(failure);
  await act(async () => vi.advanceTimersByTimeAsync(2500));
  expect(current.error).toBe("");
  expect(host.querySelectorAll("[data-codex-voice-status-read]")).toHaveLength(0);
  expect(host.querySelectorAll("[data-acp-snapshot-stale]")).toHaveLength(1);
  expect(host.textContent).toContain("ACP last result");
});

it("does not let a slow status read replace the ACP queue accepted by a later control", async () => {
  const base = snapshot("last result", true, "ready");
  const permission = { request_id: "0", title: "Run search_web?", kind: "search" };
  fixture.active.mockResolvedValue({
    ...base,
    result: { ...base.result, analyst: { ...base.result.analyst, permissions: [permission] } },
  });
  await mount();
  await act(async () =>
    [...host.querySelectorAll("button")]
      .find((b) => b.textContent === "codexVoiceShowAnalyst")!
      .click(),
  );
  const pending = deferred<ReturnType<typeof snapshot>>();
  fixture.active.mockReturnValueOnce(pending.promise);
  await act(async () => {
    void current.refresh(false);
  });
  const updated = {
    ...snapshot("last result", true).result.analyst,
    queued_inputs: 1,
    manual_tasks: [
      {
        id: "accepted",
        text: "accepted investigation",
        status: "queued",
        result: "",
        error: "",
        call_generation: null,
      },
    ],
  };
  fixture.control.mockResolvedValue({ ok: true, result: { accepted: true, analyst: updated } });
  // Answering the Runtime's permission request is a control like any other.
  await act(async () =>
    [...host.querySelectorAll("button")]
      .find((b) => b.textContent === "acpControls.allow")!
      .click(),
  );
  expect(current.analyst?.queued_inputs).toBe(1);
  await act(async () => pending.resolve(snapshot("obsolete", true, "ready")));
  expect(current.analyst?.queued_inputs).toBe(1);
  expect(current.analystWorking).toBe(true);
  expect(
    [...host.querySelectorAll("button")].some((b) =>
      b.textContent?.includes("actors:acpControls.cancel"),
    ),
  ).toBe(true);
});

it("allows a slow controller read to finish despite faster ordinary ACP snapshot polling", async () => {
  fixture.active.mockResolvedValue(snapshot("initial", true, "ready"));
  await mount();
  await act(async () =>
    [...host.querySelectorAll("button")]
      .find((b) => b.textContent === "codexVoiceShowAnalyst")!
      .click(),
  );
  const pending = deferred<ReturnType<typeof snapshot>>();
  fixture.active
    .mockReturnValueOnce(pending.promise)
    .mockResolvedValue(snapshot("ACP polling", true, "ready"));
  await act(async () => {
    void current.refresh(false);
  });
  await act(async () => vi.advanceTimersByTimeAsync(2500));
  expect(current.analyst?.last_result).toBe("ACP polling");
  await act(async () => pending.resolve(snapshot("controller completed", true, "ready")));
  expect(current.analyst?.last_result).toBe("controller completed");
});

it("recovers the controller's failed read while ordinary ACP snapshots keep arriving", async () => {
  fixture.active.mockResolvedValue(snapshot("initial", true, "ready"));
  await mount();
  await act(async () =>
    [...host.querySelectorAll("button")]
      .find((button) => button.textContent === "codexVoiceShowAnalyst")!
      .click(),
  );
  fixture.active.mockResolvedValue(failure);
  await act(async () => current.refresh(false));
  expect(current.refreshError).toBe("codexVoiceStatusStale");
  fixture.active.mockResolvedValue(snapshot("recovered ACP snapshot", true, "ready"));
  // Each fast read commits its React update before the next tick, as in the
  // browser. One batched timer jump would hide timer-reset starvation.
  for (let i = 0; i < 5; i++) {
    await act(async () => vi.advanceTimersByTimeAsync(1200));
  }
  expect(current.analyst?.last_result).toBe("recovered ACP snapshot");
  expect(current.refreshError).toBe("");
  expect(host.querySelector("[data-codex-voice-status-read]")).toBeNull();
});

it("resumes scheduled controller polling after its owned call ends without an Analyst phase change", async () => {
  await mount();
  await act(async () => current.start());
  await act(async () => current.updateAnalystSnapshot({ ...current.analyst!, phase: "ready" }));
  await act(async () => vi.advanceTimersByTimeAsync(6000));
  expect(fixture.active).toHaveBeenCalledTimes(1);
  await act(async () => current.disconnect());
  await act(async () => vi.advanceTimersByTimeAsync(5000));
  expect(fixture.active).toHaveBeenCalledTimes(2);
});

it("names an unconfirmed reset and refreshes the Voice status instead of retrying it", async () => {
  fixture.active.mockResolvedValue(snapshot("last result", false, "ready"));
  fixture.reset.mockResolvedValue({
    ok: false,
    error: {
      code: "codex_voice_recovery_pending",
      message: "Voice reset cleanup is not yet confirmed.",
      details: { retryable: false },
    },
  });
  await mount();
  const reads = fixture.active.mock.calls.length;
  let started = true;
  await act(async () => {
    started = await current.startNewAnalyst();
  });
  expect(started).toBe(false);
  expect(fixture.reset).toHaveBeenCalledOnce();
  expect(current.analystError).toBe("codexVoiceErrors.codex_voice_reset_recovery_pending");
  expect(current.error).toBe("");
  expect(fixture.active.mock.calls.length).toBeGreaterThan(reads);
});

it("says why a new session could not start and that the earlier one has stopped", async () => {
  fixture.active.mockResolvedValue(snapshot("last result", false, "ready"));
  fixture.reset.mockResolvedValue({
    ok: false,
    error: {
      code: "claude_outdated",
      message: "raw",
      details: { installed: "2.1.200", required: "2.1.259", previous_runtime_status: "stopped" },
    },
  });
  await mount();
  await act(async () => {
    await current.startNewAnalyst();
  });
  expect(current.analystError).toBe("modals:chet.previousAndProblem");
});

it("keeps another window's member call current without a Chet session until that call ends", async () => {
  const memberCall = (actor: string) => ({
    ...snapshot(),
    result: {
      ...snapshot().result,
      analyst: null,
      call: {
        generation: "peer-call",
        analyst_generation: null,
        mode: "assistant" as const,
        voice: "cove",
        connected: true,
        target: { kind: "member" as const, group_id: "g", actor_id: actor, name: actor },
        target_revision: actor === "alpha" ? 1 : 2,
      },
    },
  });
  const ended = { ...snapshot(), result: { ...snapshot().result, analyst: null, call: null } };
  fixture.active.mockResolvedValue(memberCall("alpha"));
  await mount();
  expect(current.call?.target).toMatchObject({ actor_id: "alpha" });
  expect(current.owned).toBe(false);

  // The other window switches the member, then hangs up; this window gets no focus event.
  fixture.active.mockResolvedValue(memberCall("beta"));
  await act(async () => vi.advanceTimersByTimeAsync(5000));
  expect(current.call?.target).toMatchObject({ actor_id: "beta" });
  fixture.active.mockResolvedValue(ended);
  await act(async () => vi.advanceTimersByTimeAsync(5000));
  expect(current.call).toBeNull();

  // With no call and no Chet session, this window stops reading.
  const reads = fixture.active.mock.calls.length;
  await act(async () => vi.advanceTimersByTimeAsync(30000));
  expect(fixture.active).toHaveBeenCalledTimes(reads);
});
