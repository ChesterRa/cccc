// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { VoiceTargetRoster } from "../../services/api/codexVoice";
import { CHET_TARGET, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { VoiceCallPanel } from "./VoiceCallPanel";
import { liveVoiceController, REVIEW_TARGET, voiceController } from "./voiceControllerTestSupport";

const mocks = vi.hoisted(() => ({ fetchVoiceTargets: vi.fn(), fetchVoiceNotifications: vi.fn() }));
vi.mock("../../services/api/codexVoice", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/codexVoice")>()),
  fetchVoiceTargets: mocks.fetchVoiceTargets,
  fetchVoiceNotifications: mocks.fetchVoiceNotifications,
}));
// The review's own loading is tested with it; here only who holds the screen matters.
vi.mock("../../components/modals/ProcessRecoveryDialog", () => ({
  ProcessRecoveryDialog: ({ isOpen, onClose }: { isOpen: boolean; onClose: () => void }) =>
    isOpen ? (
      <div data-recovery-review>
        <button type="button" onClick={onClose}>
          close-review
        </button>
      </div>
    ) : null,
}));
vi.mock("../../stores/useGroupStore", () => ({
  useGroupStore: (
    select: (state: {
      groupOrder: string[];
      groups: { group_id: string; title: string }[];
    }) => unknown,
  ) => select({ groupOrder: ["g1"], groups: [{ group_id: "g1", title: "Night shift" }] }),
}));
// Keys carry the namespace of the translator that read them, so a key read from the wrong
// namespace shows, and the one value a test reads: who a line is about.
vi.mock("react-i18next", () => ({
  useTranslation: (ns: string | string[]) => ({
    t: (
      key: string,
      options?: { target?: string; name?: string; provider?: string; voice?: string },
    ) => {
      const full = key.includes(":") ? key : `${Array.isArray(ns) ? ns[0] : ns}:${key}`;
      const value = [options?.target ?? options?.name, options?.provider, options?.voice]
        .filter(Boolean)
        .join("|");
      return value ? `${full}|${value}` : full;
    },
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const roster: VoiceTargetRoster = {
  groups: [
    {
      group_id: "g1",
      group_title: "Night shift",
      members: [{ actor_id: "review", name: "Review", runtime: "codex" }],
    },
  ],
};

const noSources = { messages: [], pending_count: 0, unconfirmed_count: 0, suppressed_count: 0 };

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  mocks.fetchVoiceTargets.mockReset();
  mocks.fetchVoiceTargets.mockResolvedValue({ ok: true, result: roster });
  mocks.fetchVoiceNotifications.mockReset();
  mocks.fetchVoiceNotifications.mockResolvedValue({ ok: true, result: noSources });
  useVoiceTargetStore.setState({
    idle: CHET_TARGET,
    roster: null,
    rosterFailed: false,
    idleReset: null,
  });
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

async function mount(
  controller: CodexVoiceSessionController,
  props: Partial<Parameters<typeof VoiceCallPanel>[0]> = {},
) {
  const handlers = {
    onClose: vi.fn(),
    onStart: vi.fn(),
    onOpenMessage: vi.fn(),
    onOpenVoiceSettings: vi.fn(),
  };
  await act(async () =>
    root.render(
      <VoiceCallPanel
        controller={controller}
        open
        presentation="sheet"
        isDark={false}
        {...handlers}
        {...props}
      />,
    ),
  );
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  return handlers;
}
const panel = () => document.querySelector<HTMLElement>("[data-voice-call-panel]")!;
const items = () => [...document.querySelectorAll<HTMLElement>('[cmdk-item=""]')];
const button = (text: string) =>
  [...panel().querySelectorAll<HTMLButtonElement>("button")].find((b) =>
    b.textContent?.includes(text),
  );

describe("VoiceCallPanel", () => {
  it("before a call, sets who it starts with and starts it from the panel", async () => {
    const controller = voiceController();
    const handlers = await mount(controller);
    expect(panel().textContent).toContain("chat:voiceCall.talkTo");
    expect(items().map((item) => item.textContent)).toEqual([
      "Chetmodals:chet.subtitle",
      "ReviewCodex CLI",
    ]);
    await act(async () => items()[1].click());
    expect(controller.switchTarget).toHaveBeenCalledWith(
      expect.objectContaining({ kind: "member", group_id: "g1", actor_id: "review" }),
    );
    // Start stays below the list, outside what scrolls, however long the roster is.
    const startBar = panel().querySelector<HTMLElement>("[data-voice-call-start-bar]")!;
    expect(startBar.closest(".overflow-y-auto")).toBeNull();
    await act(async () =>
      panel().querySelector<HTMLButtonElement>("[data-voice-call-start]")!.click(),
    );
    expect(handlers.onClose).toHaveBeenCalledOnce();
    expect(handlers.onStart).toHaveBeenCalledOnce();
  });

  it("names the call's live service and voice, not the next call's, and ends it", async () => {
    const controller = liveVoiceController({
      call: { ...liveVoiceController().call!, provider: "grok", voice: "aurora" },
      preferences: { provider: "codex", voice: "cove", inputDeviceId: "", outputDeviceId: "" },
    });
    await mount(controller);
    const current = panel().querySelector("[data-voice-call-current]")!.textContent;
    expect(current).toContain("chat:voiceTarget.member|Review");
    expect(current).toContain("modals:codexVoicePhase.listening");
    expect(panel().textContent).toContain(
      "chat:voiceCall.thisCall|modals:codexVoiceProviders.grok|Aurora",
    );
    expect(panel().textContent).not.toContain("Cove");
    expect(panel().textContent).toContain("chat:voiceCall.switchTo");
    await act(async () => button("chat:voiceCall.endCall")!.click());
    expect(controller.disconnect).toHaveBeenCalledOnce();
  });

  it("shows another tab's call without switching, still letting it be ended", async () => {
    const controller = liveVoiceController({
      owned: false,
      externalCall: true,
      canChooseTarget: false,
    });
    await mount(controller);
    expect(panel().textContent).toContain("modals:codexVoiceActiveElsewhere");
    expect(panel().textContent).not.toContain("chat:voiceCall.switchTo");
    expect(items()).toHaveLength(0);
    // Its results stay with the tab that holds the call.
    expect(panel().querySelector("[data-voice-call-log]")).toBeNull();
    expect(button("chat:voiceCall.endCall")).toBeDefined();
  });

  it("keeps the list readable but out of reach while a start, stop or switch settles", async () => {
    await mount(
      liveVoiceController({
        switching: { requestId: "r1", target: { kind: "chet", name: "Chet" } },
        canChooseTarget: false,
      }),
    );
    const choice = panel().querySelector<HTMLElement>("[data-voice-target-choice]")!;
    expect(choice.dataset.voiceTargetChoice).toBe("held");
    expect(choice.hasAttribute("inert")).toBe(true);
    expect(panel().querySelector("[data-voice-call-switching]")?.textContent).toBe(
      "chat:voiceTarget.switching|Chet",
    );
  });

  it("says why a start failed, offers the recovery review, and clears only the call's error", async () => {
    const controller = voiceController({
      phase: "failed",
      error: "Microphone blocked",
      recoveryOwners: ["daemon"],
      analystError: "Chet could not stop",
    });
    await mount(controller);
    expect(panel().textContent).toContain("Microphone blocked");
    // Chet's own error belongs to Chet's console.
    expect(panel().textContent).not.toContain("Chet could not stop");
    expect(button("modals:codexVoiceReviewRecoveryRecords")).toBeDefined();
    await act(async () => button("modals:codexVoiceDismissError")!.click());
    expect(controller.clearError).toHaveBeenCalledOnce();
    expect(controller.clearAnalystError).not.toHaveBeenCalled();
  });

  it("hands the screen to the recovery review and comes back to the panel after it", async () => {
    const controller = voiceController({
      phase: "failed",
      error: "Stopped",
      recoveryOwners: ["web"],
    });
    const handlers = await mount(controller);
    await act(async () => button("modals:codexVoiceReviewRecoveryRecords")!.click());
    // One modal layer at a time: the sheet steps aside for the review.
    expect(document.querySelector("[data-voice-call-panel]")).toBeNull();
    expect(document.querySelector("[data-recovery-review]")).not.toBeNull();
    expect(handlers.onClose).not.toHaveBeenCalled();
    await act(async () =>
      document.querySelector<HTMLButtonElement>("[data-recovery-review] button")!.click(),
    );
    expect(document.querySelector("[data-recovery-review]")).toBeNull();
    expect(document.querySelector("[data-voice-call-panel]")).not.toBeNull();
    // Closing the panel from outside ends the review with it.
    await act(async () => button("modals:codexVoiceReviewRecoveryRecords")!.click());
    await mount(controller, { open: false });
    expect(document.querySelector("[data-recovery-review]")).toBeNull();
    await mount(controller, { open: true });
    expect(document.querySelector("[data-recovery-review]")).toBeNull();
    expect(document.querySelector("[data-voice-call-panel]")).not.toBeNull();
  });

  it("names a voice login problem in the voice's words, links to Voice settings, and still lets a start try", async () => {
    const controller = voiceController({
      readiness: { ...voiceController().readiness!, realtime_credentials_available: false },
    });
    const handlers = await mount(controller);
    expect(panel().textContent).toContain("modals:codexVoiceCodexLoginRequired");
    expect(panel().querySelector<HTMLButtonElement>("[data-voice-call-start]")!.disabled).toBe(
      false,
    );
    await act(async () =>
      panel().querySelector<HTMLButtonElement>("[data-voice-settings-link]")!.click(),
    );
    expect(handlers.onClose).toHaveBeenCalled();
    expect(handlers.onOpenVoiceSettings).toHaveBeenCalledOnce();
  });

  it("offers a retry when the status could not be read", async () => {
    const controller = voiceController({ refreshError: "Could not read the current status." });
    await mount(controller);
    expect(panel().querySelector("[data-codex-voice-status-read]")?.textContent).toContain(
      "Could not read the current status.",
    );
    await act(async () => button("common:retry")!.click());
    expect(controller.refresh).toHaveBeenCalledOnce();
  });

  it("says when a remembered member left the list, so the next call goes to Chet", async () => {
    useVoiceTargetStore.setState({ idleReset: REVIEW_TARGET });
    await mount(voiceController());
    expect(panel().querySelector("[data-voice-call-note]")?.textContent).toBe(
      "chat:voiceTarget.reset|chat:voiceTarget.member|Review",
    );
  });

  it("lists what the voice announces and opens a source in its Group, reading only while shown", async () => {
    mocks.fetchVoiceNotifications.mockResolvedValue({
      ok: true,
      result: {
        ...noSources,
        pending_count: 1,
        messages: [
          {
            sequence: 1,
            source: { group_id: "g1", event_id: "e7" },
            kind: "background",
            by: "review",
            handoff: null,
            processed: false,
            attempted: false,
            output_status: "ready",
            suppression_reason: null,
          },
        ],
      },
    });
    const onOpenSource = vi.fn();
    const handlers = await mount(voiceController(), { onOpenSource });
    const sources = panel().querySelector<HTMLDetailsElement>("[data-voice-message-sources]")!;
    expect(sources.textContent).toContain("modals:voicePreferences.sources");
    await act(async () => sources.querySelector<HTMLButtonElement>("li button")!.click());
    expect(handlers.onClose).toHaveBeenCalledOnce();
    expect(onOpenSource).toHaveBeenCalledWith("g1", "e7");
    // A closed panel reads nothing.
    mocks.fetchVoiceNotifications.mockClear();
    await mount(voiceController(), { open: false, onOpenSource });
    await act(async () => new Promise((resolve) => setTimeout(resolve, 30)));
    expect(mocks.fetchVoiceNotifications).not.toHaveBeenCalled();
  });

  it("keeps this page's last call under its own label until the next start, and opens its links", async () => {
    const handlers = await mount(
      voiceController({
        callLog: [
          {
            kind: "outcome",
            recipients: [
              {
                name: "Review",
                groupTitle: "Night shift",
                state: "recorded",
                asked: "Check the stop errors.",
                message: { groupId: "g1", eventId: "e1" },
              },
            ],
          },
        ],
        endNotice: "modals:codexVoiceEndNotice.call_stopped",
      }),
    );
    const log = panel().querySelector<HTMLElement>("[data-voice-call-log]")!;
    expect(log.dataset.voiceCallLog).toBe("last");
    expect(log.textContent).toContain("chat:voiceCall.lastCall");
    // An ended call says how it ended, as a note rather than an error.
    expect(panel().querySelector("[data-voice-call-end-notice]")?.textContent).toContain(
      "modals:codexVoiceEndNotice.call_stopped",
    );
    await act(async () =>
      panel().querySelector<HTMLButtonElement>("[data-voice-call-line]")!.click(),
    );
    expect(handlers.onOpenMessage).toHaveBeenCalledWith("g1", "e1");

    // A page with no call of its own shows no log, and the roster says who it lists.
    await mount(voiceController());
    expect(panel().querySelector("[data-voice-call-log]")).toBeNull();
    expect(panel().querySelector("[data-voice-roster-note]")?.textContent).toBe(
      "chat:voiceCall.rosterNote",
    );
  });

  it("opens Chet from a request the call gave it that ended without an answer", async () => {
    const onOpenChet = vi.fn();
    await mount(
      voiceController({
        callLog: [{ kind: "chet_terminal", status: "failed", topic: "Check the stop errors." }],
      }),
      { onOpenChet },
    );
    await act(async () =>
      panel().querySelector<HTMLButtonElement>("[data-voice-call-line]")!.click(),
    );
    expect(onOpenChet).toHaveBeenCalledOnce();
  });

  it("keeps the start key off on a page without a secure context", async () => {
    const secure = Object.getOwnPropertyDescriptor(window, "isSecureContext");
    Object.defineProperty(window, "isSecureContext", { configurable: true, value: false });
    try {
      const handlers = await mount(voiceController());
      const start = panel().querySelector<HTMLButtonElement>("[data-voice-call-start]");
      expect(start?.disabled).toBe(true);
      await act(async () => start!.click());
      expect(handlers.onStart).not.toHaveBeenCalled();
    } finally {
      if (secure) Object.defineProperty(window, "isSecureContext", secure);
      else delete (window as { isSecureContext?: boolean }).isSecureContext;
    }
  });

  it("opens a message the call recorded in its own Group and closes the panel", async () => {
    const handlers = await mount(
      liveVoiceController({
        callLog: [
          {
            kind: "outcome",
            recipients: [
              {
                name: "Review",
                groupTitle: "Night shift",
                state: "recorded",
                asked: "Check the stop errors.",
                message: { groupId: "g1", eventId: "e1" },
              },
            ],
          },
        ],
      }),
    );
    await act(async () =>
      panel().querySelector<HTMLButtonElement>("[data-voice-call-line]")!.click(),
    );
    expect(handlers.onClose).toHaveBeenCalledOnce();
    expect(handlers.onOpenMessage).toHaveBeenCalledWith("g1", "e1");
  });
});
