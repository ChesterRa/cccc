// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vite-plus/test";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import type { AcpPermission } from "../../services/api/codexVoice";
import { CodexVoiceMobileDock } from "../../features/codexVoice/CodexVoiceShellSurfaces";
import { chetConversationStub } from "../../features/chet/chetTestSupport";
import type { CodexVoiceShellState } from "../../features/codexVoice/useCodexVoiceShell";
import { useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import { CodexVoiceDock } from "./CodexVoiceDock";

const unattended = vi.hoisted(() => ({ enabled: false, refresh: vi.fn(async () => undefined) }));
vi.mock("../../stores/useUnattendedStore", () => ({
  useUnattendedStore: (select: (state: unknown) => unknown) =>
    select({
      unattended: unattended.enabled ? { enabled: true, since: "t" } : null,
      refresh: unattended.refresh,
    }),
}));
// Keys stay bare, with the one value a test needs to read: who a line is about.
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { target?: string; name?: string; detail?: string }) => {
      const value = options?.target ?? options?.name ?? options?.detail;
      return value ? `${key}|${value}` : key;
    },
  }),
}));

function controller(
  overrides: Partial<CodexVoiceSessionController> = {},
): CodexVoiceSessionController {
  return {
    audioDeviceSnapshot: null,
    audioRef: createRef<HTMLAudioElement>(),
    phase: "idle",
    call: null,
    analyst: null,
    owned: false,
    checking: false,
    conversation: [],
    notificationPaused: false,
    microphoneMuted: false,
    playbackBlocked: false,
    outputStatus: { queued: 0, blocked: null },
    error: "",
    recoveryOwners: [],
    refreshError: "",
    isStarting: false,
    isEngaged: false,
    externalCall: false,
    analystWorking: false,
    analystWarning: "",
    preferences: { voice: "cove", inputDeviceId: "", outputDeviceId: "" },
    supportedVoices: ["cove"],
    readiness: {
      analyst_runtime: "codex",
      analyst_runtime_available: true,
      supported_modes: ["assistant", "persona"],
      realtime_credentials_available: true,
    },
    updatePreferences: vi.fn(),
    updateAnalystSnapshot: vi.fn(),
    refresh: vi.fn(async () => undefined),
    start: vi.fn(async () => undefined),
    disconnect: vi.fn(async () => undefined),
    cancelInvestigation: vi.fn(async () => true),
    toggleMicrophone: vi.fn(),
    resumeAudio: vi.fn(async () => undefined),
    startNewAnalyst: vi.fn(async () => true),
    target: { kind: "chet", name: "Chet" },
    idleTarget: { kind: "chet", name: "Chet" },
    switching: null,
    canChooseTarget: true,
    syncUnboundAnalyst: vi.fn(async () => undefined),
    switchTarget: vi.fn(),
    callLog: [],
    launchCount: 0,
    providers: [],
    clearError: vi.fn(),
    ...overrides,
  };
}

describe("CodexVoiceDock", () => {
  describe("voice target", () => {
    const review = {
      kind: "member" as const,
      group_id: "g1",
      actor_id: "review",
      name: "Review",
      group_title: "Night shift",
      runtime: "codex",
    };
    const liveCall = {
      generation: "call-1",
      mode: "assistant" as const,
      connected: true,
      voice: "cove",
      analyst_generation: null,
      target: review,
      target_revision: 1,
    };
    const live = (overrides: Partial<CodexVoiceSessionController> = {}) =>
      controller({
        phase: "listening",
        owned: true,
        isEngaged: true,
        call: liveCall,
        target: review,
        ...overrides,
      });
    const markup = (
      overrides: Partial<CodexVoiceSessionController> = {},
      variant: "sidebar" | "mobile" = "sidebar",
    ) =>
      renderToStaticMarkup(
        <CodexVoiceDock
          isDark={false}
          controller={controller(overrides)}
          variant={variant}
          onOpen={vi.fn()}
          onStart={vi.fn()}
        />,
      );
    const pickerKey = (html: string) => html.match(/<button[^>]*data-voice-target-key[^>]*>/)?.[0];

    it("offers who the voice talks to beside the start key, and names a member under Chet", () => {
      const chet = markup();
      expect(pickerKey(chet)).toContain('aria-label="chat:voiceTarget.pick"');
      expect(pickerKey(chet)).not.toContain('disabled=""');
      expect(chet).toContain('aria-label="chat:voiceTarget.start|Chet"');
      expect(chet).not.toContain("data-voice-target-line");

      const member = markup({ target: review, idleTarget: review });
      expect(member).toContain("chat:voiceTarget.line|chat:voiceTarget.member|Review");
      expect(member).toContain(
        'aria-label="chat:voiceTarget.start|chat:voiceTarget.member|Review"',
      );
      // Chet's own entry stays where it was: its console, its name and its marks.
      expect(member).toContain('aria-label="modals:chet.open"');
      expect(member).toMatch(/>Chet<\/span>/);
      expect(member).toContain('data-chet-head="idle"');
    });

    it("holds the picker whenever the controller says the agent cannot be chosen", () => {
      // canChooseTarget is decided once in the controller (see its tests); every entry follows it.
      const pending = markup({
        phase: "listening",
        owned: true,
        isEngaged: true,
        call: liveCall,
        target: review,
        switching: { requestId: "r1", target: review },
        canChooseTarget: false,
      });
      expect(pending).toContain("chat:voiceTarget.switching|chat:voiceTarget.member|Review");
      expect(pickerKey(pending)).toContain('disabled=""');
      expect(
        pickerKey(
          markup({ isStarting: true, phase: "connecting", owned: true, canChooseTarget: false }),
        ),
      ).toContain('disabled=""');
      const elsewhere = markup({
        phase: "listening",
        isEngaged: true,
        externalCall: true,
        call: liveCall,
        target: review,
        canChooseTarget: false,
      });
      expect(pickerKey(elsewhere)).toContain('disabled=""');
      expect(elsewhere).toContain('aria-label="modals:codexVoiceStopExisting"');
      // Another tab's call keeps its results there.
      expect(elsewhere).not.toContain("data-voice-call-log");
    });

    it("lists what this page's call did and opens each message in its own Group", async () => {
      (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
      const host = document.createElement("div");
      document.body.appendChild(host);
      const root = createRoot(host);
      const onOpenMessage = vi.fn();
      const render = (callLog: CodexVoiceSessionController["callLog"]) =>
        act(async () =>
          root.render(
            <CodexVoiceDock
              isDark={false}
              controller={live({ callLog })}
              onOpen={vi.fn()}
              onStart={vi.fn()}
              onOpenMessage={onOpenMessage}
            />,
          ),
        );
      const lines = () => [...host.querySelectorAll<HTMLElement>("[data-voice-call-line]")];
      try {
        await render([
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
              { name: "Chet", state: "accepted", asked: "Look at the logs." },
            ],
          },
          {
            kind: "reply",
            source: { ...review, group_id: "g2", group_title: "Day shift" },
            topic: "Stop errors",
            message: { groupId: "g2", eventId: "e9" },
          },
        ]);
        expect(lines().map((line) => line.textContent)).toEqual([
          // The Group goes with the name, so a namesake in another Group reads apart.
          "chat:voiceRelay.recorded|chat:voiceTarget.member|Review",
          "chat:voiceRelay.accepted|Chet",
          "chat:voiceRelay.replied|chat:voiceTarget.member|Review",
        ]);
        await act(async () => lines()[0].click());
        expect(onOpenMessage).toHaveBeenLastCalledWith("g1", "e1");
        // Only a line with a message is a link; a reply opens in the Group it was sent in.
        expect(lines()[1].tagName).toBe("SPAN");
        await act(async () => lines()[2].click());
        expect(onOpenMessage).toHaveBeenLastCalledWith("g2", "e9");

        // The sidebar keeps the latest four lines; a result that did not land stands out.
        await render([
          {
            kind: "outcome",
            recipients: [
              { name: "One", state: "recorded", asked: "" },
              { name: "Two", state: "rejected", asked: "", reason: "target_unavailable" },
            ],
          },
          { kind: "outcome", recipients: [], reason: "relay_busy" },
          { kind: "switched", target: { kind: "chet", name: "Chet" } },
          { kind: "switch_failed", target: review, reason: "target_unavailable" },
        ]);
        expect(lines().map((line) => line.textContent)).toEqual([
          "chat:voiceRelay.rejectedReason|Two",
          "chat:voiceRelay.notSentReason",
          "chat:voiceTarget.switched|Chet",
          "chat:voiceTarget.switchFailed|chat:voiceTarget.member|Review",
        ]);
        expect(lines()[0].className).toContain("text-amber-700");
        expect(lines()[2].className).not.toContain("text-amber-700");
        expect(lines()[3].className).toContain("text-amber-700");
        // Why something was not sent is read in full, as a phone shows no hover title; other
        // lines stay on one line.
        expect(lines()[1].className).not.toContain("truncate");
        expect(lines()[1].className).toContain("break-words");
        expect(lines()[2].className).toContain("truncate");

        // A sentence spoken across a switch gets one plain note to say it again.
        await render([{ kind: "switch_notice", revision: 2 }]);
        expect(lines().map((line) => line.textContent)).toEqual(["chat:voiceTarget.spanNotice"]);
        expect(lines()[0].className).toContain("text-amber-700");
        // Its refusal keeps the reason when only the result carries the code.
        await render([
          {
            kind: "outcome",
            recipients: [
              { name: "Two", state: "rejected", asked: "" },
              { name: "Three", state: "rejected", asked: "", reason: "target_unavailable" },
            ],
            reason: "turn_spans_switch",
            revision: 2,
          },
          { kind: "outcome", recipients: [{ name: "Four", state: "rejected", asked: "" }] },
        ]);
        expect(lines().map((line) => line.textContent)).toEqual([
          "chat:voiceRelay.rejectedReason|Two",
          "chat:voiceRelay.rejectedReason|Three",
          "chat:voiceRelay.rejected|Four",
        ]);
      } finally {
        await act(async () => root.unmount());
        host.remove();
      }
    });

    it("folds the call's own transcript under its lines, closed until asked", async () => {
      (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
      const host = document.createElement("div");
      document.body.appendChild(host);
      const root = createRoot(host);
      await act(async () =>
        root.render(
          <CodexVoiceDock
            isDark={false}
            controller={live({
              conversation: [
                { id: "u1", role: "user", text: "Tell Review to check.", final: true },
                { id: "a1", role: "assistant", text: "Sent to Review.", final: true },
              ],
            })}
            onOpen={vi.fn()}
            onStart={vi.fn()}
          />,
        ),
      );
      const toggle = host.querySelector<HTMLButtonElement>("[data-voice-call-transcript-toggle]")!;
      expect(toggle.getAttribute("aria-expanded")).toBe("false");
      expect(host.querySelector("[data-voice-call-transcript]")).toBeNull();
      await act(async () => toggle.click());
      expect(host.querySelector("[data-voice-call-transcript]")?.textContent).toContain(
        "Tell Review to check.",
      );
      await act(async () => root.unmount());
      host.remove();
    });

    it("on a phone shows the latest line, and the call bar opens the switch sheet", async () => {
      (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
      const host = document.createElement("div");
      document.body.appendChild(host);
      const root = createRoot(host);
      const onOpenTargets = vi.fn();
      try {
        await act(async () =>
          root.render(
            <CodexVoiceDock
              isDark={false}
              variant="mobile"
              controller={live({
                callLog: [
                  { kind: "outcome", recipients: [], reason: "relay_busy" },
                  { kind: "switched", target: review },
                ],
              })}
              onOpen={vi.fn()}
              onStart={vi.fn()}
              onOpenTargets={onOpenTargets}
            />,
          ),
        );
        expect(
          [...host.querySelectorAll("[data-voice-call-line]")].map((line) => line.textContent),
        ).toEqual(["chat:voiceTarget.switched|chat:voiceTarget.member|Review"]);
        const strip = host.querySelector<HTMLButtonElement>("[data-voice-target-strip]")!;
        // Only the Group's title gives way to a narrow bar; the member's name stays whole.
        expect(strip.textContent).toContain("Night shift / Review");
        await act(async () => strip.click());
        expect(onOpenTargets).toHaveBeenCalledTimes(1);
      } finally {
        await act(async () => root.unmount());
        host.remove();
      }
    });

    it("says why a start failed, and that a departed member's next call goes to Chet", async () => {
      const failed = markup({ phase: "failed", error: "Microphone blocked" });
      expect(failed).toContain("data-voice-call-note");
      expect(failed).toContain("Microphone blocked");
      // The store is read on the client; a server render would only see its first state.
      (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
      const host = document.createElement("div");
      document.body.appendChild(host);
      const root = createRoot(host);
      const render = (overrides: Partial<CodexVoiceSessionController> = {}) =>
        act(async () =>
          root.render(
            <CodexVoiceDock
              isDark={false}
              controller={controller(overrides)}
              onOpen={vi.fn()}
              onStart={vi.fn()}
            />,
          ),
        );
      useVoiceTargetStore.setState({ idleReset: review });
      try {
        await render();
        expect(host.querySelector("[data-voice-call-note]")?.textContent).toBe(
          "chat:voiceTarget.reset|chat:voiceTarget.member|Review",
        );
        // A running call takes the place of both notes.
        await render({
          phase: "listening",
          owned: true,
          isEngaged: true,
          call: liveCall,
          target: review,
          error: "Microphone blocked",
        });
        expect(host.querySelector("[data-voice-call-note]")).toBeNull();
      } finally {
        useVoiceTargetStore.setState({ idleReset: null });
        await act(async () => root.unmount());
        host.remove();
      }
    });
  });

  it.each(["sidebar", "mobile", "collapsed"] as const)(
    "marks something new in Chet's history on the %s entry, naming it only in its tooltip",
    (surface) => {
      const markup = (unread: boolean) =>
        renderToStaticMarkup(
          <CodexVoiceDock
            isDark={false}
            controller={controller()}
            chetUnread={unread}
            variant={surface === "mobile" ? "mobile" : "sidebar"}
            collapsed={surface === "collapsed"}
            onOpen={vi.fn()}
            onStart={vi.fn()}
          />,
        );
      expect(markup(false)).not.toContain("data-chet-unread");
      const unread = markup(true);
      expect(unread).toContain("data-chet-unread");
      expect(unread).toContain('aria-label="modals:chet.open · modals:chet.unread"');
      expect(unread).toContain("Chet · modals:chet.subtitle · modals:chet.unread");
    },
  );

  it.each(["sidebar", "mobile", "collapsed"] as const)(
    "shows Chet's head in the %s dock, moving only while Chet itself works",
    (surface) => {
      const markup = (overrides: Partial<CodexVoiceSessionController>, chetWorking = false) =>
        renderToStaticMarkup(
          <CodexVoiceDock
            isDark={false}
            controller={controller(overrides)}
            chetWorking={chetWorking}
            variant={surface === "mobile" ? "mobile" : "sidebar"}
            collapsed={surface === "collapsed"}
            onOpen={vi.fn()}
            onStart={vi.fn()}
          />,
        );
      expect(markup({})).toContain('data-chet-head="idle"');
      expect(markup({}, true)).toContain('data-chet-head="working"');
      expect(markup({ analystWorking: true })).toContain('data-chet-head="working"');
      // A live call is not Chet's work: the call controls show it and the head stays idle. The
      // phone's call bar keeps Chet's key beside the name of who the call talks to.
      const inCall = markup({ phase: "listening", owned: true, isEngaged: true });
      expect(inCall).toContain('data-chet-head="idle"');
      if (surface === "mobile") expect(inCall).toContain("data-voice-target-strip");
      // Something that needs a look takes the head's place with the alert mark.
      expect(markup({ error: "Needs attention" })).not.toContain("data-chet-head");
    },
  );

  it.each(["sidebar", "mobile", "collapsed"] as const)(
    "names Chet, not the next call's service, in the %s dock before a call",
    (surface) => {
      const html = renderToStaticMarkup(
        <CodexVoiceDock
          isDark={false}
          controller={controller({
            preferences: { provider: "grok", voice: "eve", inputDeviceId: "", outputDeviceId: "" },
          })}
          variant={surface === "mobile" ? "mobile" : "sidebar"}
          collapsed={surface === "collapsed"}
          onOpen={vi.fn()}
          onStart={vi.fn()}
        />,
      );
      expect(html).toContain("modals:chet.subtitle");
      expect(html).not.toContain("modals:codexVoiceProviders.grok");
      expect(html).not.toContain("Eve");
      if (surface !== "collapsed") expect(html).toMatch(/>Chet<\/span>/);
    },
  );

  it.each(["sidebar", "mobile", "collapsed"] as const)(
    "names unattended mode in the %s dock on its own line beside Chet's own state",
    (surface) => {
      const markup = (chetWorking = false, overrides: Partial<CodexVoiceSessionController> = {}) =>
        renderToStaticMarkup(
          <CodexVoiceDock
            isDark={false}
            controller={controller(overrides)}
            chetWorking={chetWorking}
            variant={surface === "mobile" ? "mobile" : "sidebar"}
            collapsed={surface === "collapsed"}
            onOpen={vi.fn()}
            onStart={vi.fn()}
          />,
        );
      unattended.enabled = true;
      try {
        const idle = markup();
        expect(idle).toContain("modals:chet.unattendedOn");
        const working = markup(true);
        expect(working).toContain("modals:chet.unattendedOn · modals:chet.state.working");
        // A call or something that needs a look keeps the mode named beside it.
        const attention = markup(false, { error: "Needs attention" });
        expect(attention).toContain("modals:chet.unattendedOn · layout:codexVoiceAttention");
        expect(markup(false, { phase: "listening", owned: true, isEngaged: true })).toContain(
          "modals:chet.unattendedOn",
        );
        // Copies would wait for a Chet that cannot run, so the entry asks for a look.
        const cannotRun = {
          readiness: { ...controller().readiness!, analyst_runtime_available: false },
        };
        const runtimeAttention = markup(false, cannotRun);
        expect(runtimeAttention).toContain("modals:chet.unattendedOn · layout:codexVoiceAttention");
        if (surface !== "collapsed") {
          // Visible docks keep unattended on its own non-truncated row so states never clip it.
          expect(runtimeAttention).toMatch(
            /<span data-chet-unattended="true" class="[^"]*">modals:chet\.unattendedOn<\/span>/,
          );
          expect(runtimeAttention).not.toMatch(
            /<span data-chet-unattended="true" class="[^"]*truncate[^"]*">/,
          );
          expect(runtimeAttention).toMatch(/>layout:codexVoiceAttention<\/span>/);
          expect(idle).not.toContain("modals:chet.subtitle");
        }
      } finally {
        unattended.enabled = false;
      }
      expect(markup()).not.toContain("modals:chet.unattendedOn");
      expect(markup()).not.toContain("data-chet-unattended");
      // Without the mode, a Runtime problem stays inside Chet's panel as before.
      expect(
        markup(false, {
          readiness: { ...controller().readiness!, analyst_runtime_available: false },
        }),
      ).not.toContain("layout:codexVoiceAttention");
    },
  );

  it("keeps the live call identity when next-call preferences differ", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller({
          phase: "idle",
          isEngaged: true,
          externalCall: true,
          call: {
            provider: "grok",
            voice: "aurora",
            generation: "call-1",
            analyst_generation: null,
            mode: "assistant",
            connected: true,
          },
          preferences: { provider: "codex", voice: "cove", inputDeviceId: "", outputDeviceId: "" },
        })}
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );
    expect(html).toContain("modals:codexVoiceProviders.grok");
    expect(html).toContain("Aurora");
    expect(html).toContain("modals:codexVoiceActiveElsewhere");
    expect(html).not.toContain("Cove");
  });

  it("shows stale status instead of advertising ready after a failed snapshot read", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller({ refreshError: "read failed" })}
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );
    expect(html).toContain("modals:codexVoiceStatusStaleLabel");
    expect(html).not.toContain("modals:codexVoicePhase.failed");
    expect(html).not.toContain("modals:codexVoicePhase.idle");
  });

  it("keeps Chet available when only the voice call is not ready", () => {
    const state = controller();
    state.readiness = { ...state.readiness!, realtime_credentials_available: false };
    const html = renderToStaticMarkup(
      <CodexVoiceDock isDark={false} controller={state} onOpen={vi.fn()} onStart={vi.fn()} />,
    );
    // Text needs no Realtime credentials, so a voice problem does not mark Chet as blocked.
    expect(html).toContain("modals:chet.subtitle");
    expect(html).not.toContain("modals:codexVoiceCallBlocked");
    expect(html).not.toContain("modals:codexVoicePhase.idle");
  });

  it("shows a queued or running warm investigation instead of Analyst ready", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller({
          analyst: {
            generation: "A",
            phase: "ready",
            tui_ready: false,
            last_result: "",
            warning: "",
          },
          analystWorking: true,
        })}
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );
    expect(html).toContain("modals:chet.state.working");
    expect(html).not.toContain("layout:codexVoiceAnalystReady");
  });

  it("claims nothing about readiness before the first snapshot", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller({ readiness: null })}
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );
    expect(html).toContain("modals:chet.subtitle");
    expect(html).not.toContain("modals:codexVoicePhase.idle");
  });

  it("shows Chet's own work while no Analyst snapshot reports it", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller()}
        chetWorking
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );
    expect(html).toContain("modals:chet.state.working");
    expect(html).toContain('data-chet-head="working"');
  });

  it.each(["sidebar", "mobile", "collapsed"] as const)(
    "marks %s dock as needing attention when Analyst is working but waiting on a permission approval",
    (surface) => {
      const renderDock = (permissions: AcpPermission[]) =>
        renderToStaticMarkup(
          <CodexVoiceDock
            isDark={false}
            controller={controller({
              analystWorking: true,
              analyst: {
                generation: "analyst-perm",
                tui_ready: false,
                phase: "working",
                last_result: "",
                warning: "",
                structured: true,
                permissions,
              },
            })}
            chetWorking
            variant={surface === "mobile" ? "mobile" : "sidebar"}
            collapsed={surface === "collapsed"}
            onOpen={vi.fn()}
            onStart={vi.fn()}
          />,
        );

      unattended.enabled = true;
      try {
        const waiting = renderDock([
          { request_id: "perm-1", kind: "permission", title: "Run command" },
        ]);
        expect(waiting).toContain("modals:chet.unattendedOn · layout:codexVoiceAttention");
        expect(waiting).not.toContain("modals:chet.state.working");
        expect(waiting).not.toContain("data-chet-head");

        const resumed = renderDock([]);
        expect(resumed).toContain("modals:chet.unattendedOn · modals:chet.state.working");
        expect(resumed).not.toContain("layout:codexVoiceAttention");
        expect(resumed).toContain('data-chet-head="working"');
      } finally {
        unattended.enabled = false;
      }

      const waitingWithoutUnattended = renderDock([
        { request_id: "perm-1", kind: "permission", title: "Run command" },
      ]);
      expect(waitingWithoutUnattended).toContain("layout:codexVoiceAttention");
      expect(waitingWithoutUnattended).not.toContain("data-chet-head");
    },
  );

  it.each(["sidebar", "mobile", "collapsed"] as const)(
    "marks %s dock as needing attention when Chet cannot start due to a host problem",
    (surface) => {
      const renderDock = (chetAttention: boolean) =>
        renderToStaticMarkup(
          <CodexVoiceDock
            isDark={false}
            controller={controller()}
            chetAttention={chetAttention}
            variant={surface === "mobile" ? "mobile" : "sidebar"}
            collapsed={surface === "collapsed"}
            onOpen={vi.fn()}
            onStart={vi.fn()}
          />,
        );

      unattended.enabled = true;
      try {
        const blocked = renderDock(true);
        expect(blocked).toContain("modals:chet.unattendedOn · layout:codexVoiceAttention");
        expect(blocked).not.toContain("data-chet-head");

        const cleared = renderDock(false);
        expect(cleared).not.toContain("layout:codexVoiceAttention");
        expect(cleared).toContain('data-chet-head="idle"');
      } finally {
        unattended.enabled = false;
      }

      const blockedWithoutUnattended = renderDock(true);
      expect(blockedWithoutUnattended).toContain("layout:codexVoiceAttention");
      expect(blockedWithoutUnattended).not.toContain("data-chet-head");
    },
  );

  it("keeps two stable global actions: open console and start voice", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller()}
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );

    expect(html).toContain('aria-label="modals:chet.open"');
    expect(html).toContain('aria-label="chat:voiceTarget.start|Chet"');
    expect(html).toContain("lucide-audio-lines");
    expect(html).not.toContain("lucide-mic");
    expect(html).not.toContain("g_alpha");
    expect(html).not.toContain("Settings");
  });

  it("changes only the call control to stop while voice is active", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller({ phase: "listening", owned: true, isEngaged: true })}
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );

    expect(html).toContain('aria-label="modals:chet.open"');
    expect(html).toContain('aria-label="modals:codexVoiceStop"');
    expect(html).not.toContain("modals:codexVoiceMute");
  });

  it("preserves the same two semantics in the collapsed sidebar", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller()}
        collapsed
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );

    expect(html).toContain('aria-label="modals:chet.open"');
    expect(html).toContain('aria-label="chat:voiceTarget.start|Chet"');
    // Who the voice talks to can be changed without widening the sidebar.
    expect(html).toContain("data-voice-target-key");
  });

  it("reports the global assistant without exposing Group state", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceDock
        isDark={false}
        controller={controller({
          analyst: {
            generation: "analyst-1",
            tui_ready: true,
            phase: "ready",
            last_result: "",
            warning: "",
          },
        })}
        onOpen={vi.fn()}
        onStart={vi.fn()}
      />,
    );

    expect(html).toContain("modals:chet.subtitle");
    expect(html).not.toContain("Alpha");
    expect(html).not.toContain("g_beta");
  });

  it("reads unattended mode again when the page becomes visible", () => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    unattended.refresh.mockClear();
    const host = document.createElement("div");
    document.body.appendChild(host);
    const root = createRoot(host);
    act(() =>
      root.render(
        <CodexVoiceDock
          isDark={false}
          controller={controller()}
          onOpen={vi.fn()}
          onStart={vi.fn()}
        />,
      ),
    );
    expect(unattended.refresh).toHaveBeenCalledTimes(1);
    act(() => document.dispatchEvent(new Event("visibilitychange")));
    expect(unattended.refresh).toHaveBeenCalledTimes(2);
    act(() => root.unmount());
    document.dispatchEvent(new Event("visibilitychange"));
    expect(unattended.refresh).toHaveBeenCalledTimes(2);
    host.remove();
  });

  it("shows the mobile dock bar for every attention state even when idle and not engaged", () => {
    const voiceFor = (
      controllerOverrides: Partial<CodexVoiceSessionController> = {},
      chetOverrides: Parameters<typeof chetConversationStub>[0] = {},
    ): CodexVoiceShellState =>
      ({
        controller: controller(controllerOverrides),
        chet: chetConversationStub(chetOverrides),
        analystSettings: { hasChanges: false },
        setAnalystSettingsActive: vi.fn(),
        detailsOpen: false,
        start: vi.fn(),
        openDetails: vi.fn(),
        closeDetails: vi.fn(),
      }) as unknown as CodexVoiceShellState;

    expect(renderToStaticMarkup(<CodexVoiceMobileDock isDark={false} voice={voiceFor()} />)).toBe(
      "",
    );

    const withStartProblem = renderToStaticMarkup(
      <CodexVoiceMobileDock
        isDark={false}
        voice={voiceFor(
          {},
          {
            status: {
              generation: null,
              preparing: [],
              queued: [],
              working: [],
              history_write_failed: false,
              start_problem: { code: "start_failed" },
              owner_busy: false,
            },
          },
        )}
      />,
    );
    expect(withStartProblem).toContain("layout:codexVoiceAttention");

    const withPermission = renderToStaticMarkup(
      <CodexVoiceMobileDock
        isDark={false}
        voice={voiceFor({
          analyst: {
            generation: "a1",
            tui_ready: false,
            phase: "needs_attention",
            last_result: "",
            warning: "",
            structured: true,
            permissions: [{ request_id: "p1", kind: "permission", title: "Approve" }],
          },
        })}
      />,
    );
    expect(withPermission).toContain("layout:codexVoiceAttention");

    unattended.enabled = true;
    try {
      const withUnavailableRuntime = renderToStaticMarkup(
        <CodexVoiceMobileDock
          isDark={false}
          voice={voiceFor({
            readiness: { ...controller().readiness!, analyst_runtime_available: false },
          })}
        />,
      );
      expect(withUnavailableRuntime).toContain(
        "modals:chet.unattendedOn · layout:codexVoiceAttention",
      );
    } finally {
      unattended.enabled = false;
    }
  });
});
