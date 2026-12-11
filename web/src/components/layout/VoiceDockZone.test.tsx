// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import {
  liveVoiceController,
  REVIEW_TARGET,
  voiceController,
} from "../../features/codexVoice/voiceControllerTestSupport";
import { VoiceDockZone } from "./VoiceDockZone";

// Keys carry their namespace and the one value a test reads: who a line is about.
vi.mock("react-i18next", () => ({
  useTranslation: (ns: string | string[]) => ({
    t: (key: string, options?: { target?: string; name?: string; state?: string }) => {
      const full = key.includes(":") ? key : `${Array.isArray(ns) ? ns[0] : ns}:${key}`;
      const value = [options?.target ?? options?.name, options?.state].filter(Boolean).join("|");
      return value ? `${full}|${value}` : full;
    },
  }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
let host: HTMLDivElement | null = null;
let root: ReturnType<typeof createRoot> | null = null;
afterEach(async () => {
  if (root) await act(async () => root!.unmount());
  host?.remove();
  host = null;
  root = null;
});
async function mount(
  controller: CodexVoiceSessionController,
  variant: "row" | "collapsed" = "row",
) {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  const onOpenPanel = vi.fn();
  await act(async () =>
    root!.render(
      <VoiceDockZone controller={controller} variant={variant} onOpenPanel={onOpenPanel} />,
    ),
  );
  return onOpenPanel;
}
const markup = (controller: CodexVoiceSessionController, variant: "row" | "collapsed" = "row") =>
  renderToStaticMarkup(
    <VoiceDockZone controller={controller} variant={variant} onOpenPanel={vi.fn()} />,
  );

describe("VoiceDockZone", () => {
  it("is a named key before a call, opening the call panel", async () => {
    const onOpenPanel = await mount(voiceController());
    const key = host!.querySelector<HTMLButtonElement>("[data-voice-entry]")!;
    expect(key.textContent).toBe("chat:voiceCall.entryShort");
    // The short word is the key's own; its tooltip and name keep the full one.
    expect(key.getAttribute("title")).toBe("chat:voiceCall.entry");
    expect(key.getAttribute("aria-label")).toBe("chat:voiceCall.entry");
    // Idle it is Chet's peer, not a framed action attached to Chet.
    expect(key.className).not.toMatch(/(^|\s)border(\s|-\[)/);
    expect(key.className).toContain("font-semibold");
    expect(host!.querySelector("[data-voice-end-call]")).toBeNull();
    await act(async () => key.click());
    expect(onOpenPanel).toHaveBeenCalledOnce();
  });

  it("names who the call is with and the Group in a call, with its own end key", async () => {
    const controller = liveVoiceController();
    const onOpenPanel = await mount(controller);
    const entry = host!.querySelector<HTMLButtonElement>("[data-voice-entry]")!;
    expect(entry.textContent).toBe("ReviewNight shift");
    expect(entry.title).toBe("chat:voiceTarget.member|Review · modals:codexVoicePhase.listening");
    expect(entry.getAttribute("aria-label")).toBe(
      "chat:voiceCall.cardLabel|chat:voiceTarget.member|Review|modals:codexVoicePhase.listening",
    );
    await act(async () => entry.click());
    expect(onOpenPanel).toHaveBeenCalledOnce();
    await act(async () => host!.querySelector<HTMLButtonElement>("[data-voice-end-call]")!.click());
    expect(controller.disconnect).toHaveBeenCalledOnce();
    expect(host!.querySelector("[data-voice-end-call]")!.getAttribute("aria-label")).toBe(
      "chat:voiceCall.endCall",
    );
  });

  it("shows the listening and speaking states in the mark, moving only while speaking", () => {
    const listening = markup(liveVoiceController(), "collapsed");
    expect(listening).toContain('data-voice-call-mark="listening"');
    expect(listening).not.toContain('data-status-motion="working"');
    const speaking = markup(liveVoiceController({ phase: "speaking" }), "collapsed");
    expect(speaking).toContain('data-voice-call-mark="speaking"');
    expect(speaking).toContain('data-status-motion="working"');
    // Blocked playback means nothing is heard, so nothing moves.
    expect(
      markup(liveVoiceController({ phase: "speaking", playbackBlocked: true }), "collapsed"),
    ).not.toContain('data-status-motion="working"');
  });

  it("gives the card's mark space to the name beside the microphone key, in a live call only", () => {
    for (const phase of ["listening", "speaking"] as const) {
      expect(markup(liveVoiceController({ phase }))).not.toContain("data-voice-call-mark");
    }
    // States that need a look keep their mark: the alert, or the switch's waveform.
    const blocked = markup(liveVoiceController({ phase: "speaking", playbackBlocked: true }));
    expect(blocked).toContain('data-voice-dock-zone="attention"');
    expect(blocked).toContain("lucide-circle-alert");
    const switching = markup(
      liveVoiceController({
        switching: { requestId: "r1", target: { kind: "chet", name: "Chet" } },
      }),
    );
    expect(switching).toContain('data-voice-call-mark="switching"');
  });

  it("puts this page's call microphone key beside its end key, amber when muted", async () => {
    const controller = liveVoiceController();
    await mount(controller);
    const key = host!.querySelector<HTMLButtonElement>("[data-voice-mute]")!;
    expect(key.dataset.voiceMute).toBe("live");
    expect(key.getAttribute("aria-pressed")).toBe("false");
    expect(key.getAttribute("aria-label")).toBe("modals:codexVoiceMute");
    expect(key.nextElementSibling?.hasAttribute("data-voice-end-call")).toBe(true);
    await act(async () => key.click());
    expect(controller.toggleMicrophone).toHaveBeenCalledOnce();

    const muted = markup(liveVoiceController({ microphoneMuted: true }));
    expect(muted).toContain('data-voice-mute="muted"');
    expect(muted).toContain('aria-pressed="true"');
    expect(muted).toContain('aria-label="modals:codexVoiceUnmute"');
    expect(muted).toContain("border-amber-600");
    // The card's name and tooltip say the microphone is off, not that the call listens.
    expect(muted).toContain("modals:codexVoiceMicrophoneMuted");
    expect(markup(liveVoiceController(), "collapsed")).toContain('data-voice-mute="live"');
    expect(markup(liveVoiceController({ phase: "stopping" }))).toMatch(
      /data-voice-mute="live"[^>]*disabled=""|disabled=""[^>]*data-voice-mute="live"/,
    );
  });

  it("leaves the microphone key to the page that holds the call", () => {
    for (const variant of ["row", "collapsed"] as const) {
      expect(markup(voiceController(), variant)).not.toContain("data-voice-mute");
      expect(
        markup(liveVoiceController({ owned: false, externalCall: true }), variant),
      ).not.toContain("data-voice-mute");
    }
  });

  it("asks for a look during a call when it has an error or its playback is blocked", () => {
    for (const overrides of [{ error: "Realtime did not confirm" }, { playbackBlocked: true }]) {
      const html = markup(liveVoiceController(overrides));
      expect(html).toContain('data-voice-dock-zone="attention"');
      expect(html).toContain("border-amber-600");
      // The call goes on: who it talks to and the end key stay.
      expect(html).toContain(">Review</span>");
      expect(html).toContain("data-voice-end-call");
      expect(html).toContain("modals:codexVoicePhase.failed");
    }
    // Another tab's blocked playback is that tab's to resolve.
    expect(
      markup(liveVoiceController({ owned: false, externalCall: true, playbackBlocked: true })),
    ).toContain('data-voice-dock-zone="elsewhere"');
  });

  it("keeps the confirmed target while a switch waits, and says so in the tooltip", () => {
    const html = markup(
      liveVoiceController({
        switching: { requestId: "r1", target: { kind: "chet", name: "Chet" } },
        canChooseTarget: false,
      }),
    );
    expect(html).toContain('data-voice-dock-zone="switching"');
    expect(html).toContain(">Review</span>");
    expect(html).toContain("chat:voiceTarget.switching|Chet");
    expect(html).toContain("border-dashed");
  });

  it("keeps a call in another tab's target and Group, and lets it be ended here", () => {
    const html = markup(
      liveVoiceController({ owned: false, externalCall: true, canChooseTarget: false }),
    );
    expect(html).toContain('data-voice-dock-zone="elsewhere"');
    expect(html).toContain(">Review</span>");
    expect(html).toContain(">Night shift</span>");
    expect(html).toContain("modals:codexVoiceActiveElsewhere");
    expect(html).toContain("data-voice-end-call");
  });

  it("says a call that failed, at the start or later, failed and opens the panel for why", () => {
    const html = markup(voiceController({ phase: "failed", error: "Microphone blocked" }));
    expect(html).toContain('data-voice-dock-zone="failed"');
    expect(html).toContain("chat:voiceCall.failed");
    expect(html).toContain("chat:voiceCall.failedOpen");
    expect(html).toContain('aria-label="chat:voiceCall.failedLabel"');
    expect(html).not.toContain("data-voice-end-call");
    // The reason itself stays in the panel, not in the narrow row.
    expect(html).not.toContain("Microphone blocked");
    // A call the host ended after a problem leaves the phase idle; the reason still shows.
    expect(markup(voiceController({ phase: "idle", error: "Ended by the host" }))).toContain(
      'data-voice-dock-zone="failed"',
    );
    expect(markup(voiceController({ phase: "idle" }))).toContain('data-voice-dock-zone="idle"');
  });

  it("shows the phase on the second line while connecting", () => {
    const html = markup(
      voiceController({
        phase: "connecting",
        isEngaged: true,
        isStarting: true,
        owned: true,
        target: REVIEW_TARGET,
      }),
    );
    expect(html).toContain('data-voice-dock-zone="connecting"');
    expect(html).toContain(">modals:codexVoicePhase.connecting</span>");
  });

  it("keeps one key in the collapsed sidebar, with an end key only during a call", () => {
    expect(markup(voiceController(), "collapsed")).not.toContain("data-voice-end-call");
    const inCall = markup(liveVoiceController(), "collapsed");
    expect(inCall).toContain("data-voice-entry");
    expect(inCall).toContain("data-voice-end-call");
  });
});
