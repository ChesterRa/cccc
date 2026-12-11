// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vite-plus/test";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import {
  liveVoiceController,
  voiceController,
} from "../../features/codexVoice/voiceControllerTestSupport";
import type { ChetDim } from "../../features/chet/chetLifecycle";
import { ChetDockEntry } from "./ChetDockEntry";

const unattended = vi.hoisted(() => ({ enabled: false, refresh: vi.fn(async () => undefined) }));
vi.mock("../../stores/useUnattendedStore", () => ({
  useUnattendedStore: (select: (state: unknown) => unknown) =>
    select({
      unattended: unattended.enabled ? { enabled: true, since: "t" } : null,
      refresh: unattended.refresh,
    }),
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

const permission = { request_id: "p1", kind: "permission" as const, title: "Run command" };
const markup = (
  overrides: Partial<CodexVoiceSessionController> = {},
  props: {
    chetWorking?: boolean;
    chetAttention?: boolean;
    chetUnread?: boolean;
    chetDim?: ChetDim | null;
    compact?: boolean;
    half?: boolean;
  } = {},
  controller = voiceController(overrides),
) => renderToStaticMarkup(<ChetDockEntry controller={controller} onOpen={vi.fn()} {...props} />);

describe("ChetDockEntry", () => {
  it("names Chet as the global assistant and opens its console", async () => {
    expect(markup()).toContain(">Chet</span>");
    // Idle shows no word under the name; what Chet is stays in the tooltip.
    expect(markup()).not.toMatch(/>modals:chet\.subtitle</);
    expect(markup()).toContain('title="Chet · modals:chet.subtitle"');
    expect(markup()).toContain('aria-label="modals:chet.open"');
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const onOpen = vi.fn();
    await act(async () =>
      root.render(<ChetDockEntry controller={voiceController()} onOpen={onOpen} />),
    );
    await act(async () => host.querySelector("button")!.click());
    expect(onOpen).toHaveBeenCalledOnce();
    await act(async () => root.unmount());
    host.remove();
  });

  it("dims Chet's head like a member's while it is not running, with the reason as its tip", () => {
    expect(markup()).not.toContain("grayscale");
    for (const [dim, word] of [
      ["not_started", "modals:chet.lifecycle.notStarted"],
      ["stopped", "actors:stopped"],
      ["paused", "modals:chet.lifecycle.paused"],
    ] as const) {
      const entry = markup({}, { chetDim: dim });
      expect(entry).toContain("opacity-[0.45] grayscale");
      // The word replaces "Global assistant" in the tooltip and never shows under the name.
      expect(entry).toContain(`title="Chet · ${word}"`);
      expect(entry).not.toContain(`>${word}<`);
    }
  });

  it("moves Chet's head only while Chet itself works; a call never does", () => {
    expect(markup()).toContain('data-chet-head="idle"');
    expect(markup({}, { chetWorking: true })).toContain('data-chet-head="working"');
    expect(markup({ analystWorking: true })).toContain('data-chet-head="working"');
    expect(markup({}, {}, liveVoiceController())).toContain('data-chet-head="idle"');
    // Whoever the call is with, its failure is the call's: Chet's head stays.
    expect(markup({ phase: "failed", error: "Microphone blocked" })).toContain(
      'data-chet-head="idle"',
    );
    expect(markup({ playbackBlocked: true, refreshError: "read failed" })).not.toContain(
      "layout:codexVoiceAttention",
    );
  });

  it("asks for a look for Chet's own approvals, failed actions and start problems", () => {
    const waiting = markup({
      analystWorking: true,
      analyst: {
        generation: "a1",
        tui_ready: false,
        phase: "working",
        last_result: "",
        warning: "",
        structured: true,
        permissions: [permission],
      },
    });
    expect(waiting).toContain("layout:codexVoiceAttention");
    expect(waiting).not.toContain("data-chet-head");
    expect(markup({ analystError: "Could not stop" })).toContain("layout:codexVoiceAttention");
    expect(markup({}, { chetAttention: true })).toContain("layout:codexVoiceAttention");
  });

  it("names unattended mode on its own line beside Chet's own state", () => {
    unattended.enabled = true;
    try {
      const idle = markup();
      expect(idle).toMatch(
        /<span data-chet-unattended="true" class="[^"]*">modals:chet\.unattendedOn<\/span>/,
      );
      // A half too narrow for the word ends it with an ellipsis; the tooltip keeps it whole.
      expect(idle).toContain('title="Chet · modals:chet.unattendedOn"');
      expect(idle).not.toContain("modals:chet.subtitle");
      expect(markup({}, { chetWorking: true })).toContain(">modals:chet.state.working</span>");
      // Copies would wait for a Chet that cannot run, so the entry asks for a look.
      const cannotRun = markup({
        readiness: { ...voiceController().readiness!, analyst_runtime_available: false },
      });
      expect(cannotRun).toContain(">layout:codexVoiceAttention</span>");
      expect(cannotRun).toContain(
        'title="Chet · modals:chet.unattendedOn · layout:codexVoiceAttention"',
      );
    } finally {
      unattended.enabled = false;
    }
    // Without the mode, a Runtime problem stays inside Chet's console.
    expect(
      markup({ readiness: { ...voiceController().readiness!, analyst_runtime_available: false } }),
    ).not.toContain("layout:codexVoiceAttention");
    expect(markup()).not.toContain("data-chet-unattended");
  });

  it("centres its head and name as half of the tool row, and starts at the left alone", () => {
    const half = markup({}, { half: true });
    expect(half).toContain('data-chet-dock-entry="full"');
    expect(half).toMatch(/<button[^>]*class="[^"]*\bw-full\b[^"]*\bjustify-center\b/);
    expect(markup()).not.toMatch(/<button[^>]*class="[^"]*\bjustify-center\b/);
    expect(markup()).toMatch(/<button[^>]*class="[^"]*\bflex-1\b/);
  });

  it("keeps the head and its marks when compact, with the words in the tooltip", () => {
    const compact = markup({}, { compact: true, chetUnread: true, chetWorking: true });
    expect(compact).not.toContain(">Chet</span>");
    expect(compact).toContain("data-chet-unread");
    expect(compact).toContain('data-chet-head="working"');
    expect(compact).toContain('title="Chet · modals:chet.state.working · modals:chet.unread"');
    expect(compact).toContain('aria-label="modals:chet.open · modals:chet.unread"');
  });

  it("reads unattended mode again when the page becomes visible", () => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    unattended.refresh.mockClear();
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    act(() => root.render(<ChetDockEntry controller={voiceController()} onOpen={vi.fn()} />));
    expect(unattended.refresh).toHaveBeenCalledTimes(1);
    act(() => document.dispatchEvent(new Event("visibilitychange")));
    expect(unattended.refresh).toHaveBeenCalledTimes(2);
    act(() => root.unmount());
    document.dispatchEvent(new Event("visibilitychange"));
    expect(unattended.refresh).toHaveBeenCalledTimes(2);
    host.remove();
  });
});
