import { createRef } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { CodexVoiceAnalystModal } from "./CodexVoiceAnalystModal";
import { chetConversationStub, chetPanelSettingsProps } from "../../features/chet/chetTestSupport";
import { voiceController } from "../../features/codexVoice/voiceControllerTestSupport";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../hooks/useModalA11y", () => ({
  useModalA11y: () => ({ modalRef: createRef<HTMLDivElement>() }),
}));
vi.mock("../../features/codexVoice/VoiceAnalystTerminal", () => ({
  VoiceAnalystTerminal: ({ isVisible }: { isVisible: boolean }) => (
    <div data-visible={String(isVisible)}>embedded-analyst-terminal</div>
  ),
}));

afterEach(() => {
  vi.unstubAllGlobals();
});

const controller = voiceController;

const readyAnalyst = {
  generation: "analyst-1",
  tui_ready: true,
  phase: "ready" as const,
  last_result: "",
  warning: "",
};

describe("CodexVoiceAnalystModal", () => {
  it("shows Chet's head in the title, moving while Chet works as in the dock", () => {
    const markup = (working: boolean, analystWorking: boolean) =>
      renderToStaticMarkup(
        <CodexVoiceAnalystModal
          {...chetPanelSettingsProps()}
          chet={chetConversationStub({ working })}
          isOpen
          isDark={false}
          isSmallScreen={false}
          controller={controller({ analystWorking })}
          onClose={vi.fn()}
        />,
      );
    expect(markup(false, false)).toContain('data-chet-head="idle"');
    expect(markup(true, false)).toContain('data-chet-head="working"');
    expect(markup(false, true)).toContain('data-chet-head="working"');
  });

  it("does not ask for attention first while Chet is about to try again by itself", () => {
    const status = {
      generation: "analyst-1",
      preparing: [],
      queued: [],
      working: [],
      history_write_failed: false,
      start_problem: null,
      owner_busy: false,
      manually_stopped: false,
    };
    const backoff = { waiting: 16, next_try_at: "2026-12-27T18:10:00Z" };
    const markup = (waits: boolean, phase: "needs_attention" | "working" = "needs_attention") =>
      renderToStaticMarkup(
        <CodexVoiceAnalystModal
          {...chetPanelSettingsProps()}
          chet={chetConversationStub({
            lifecycle: "running",
            status: waits ? { ...status, backoff } : status,
          })}
          isOpen
          isDark={false}
          isSmallScreen={false}
          controller={controller({
            analyst: {
              ...readyAnalyst,
              runtime: "claude",
              phase,
              last_error: phase === "working" ? "" : "Credit balance is too low",
            },
          })}
          onClose={vi.fn()}
        />,
      );
    expect(markup(false)).toContain("codexVoiceAnalystPhase.needs_attention");
    expect(markup(true)).not.toContain("codexVoiceAnalystPhase.needs_attention");
    expect(markup(true)).toContain("chet.backoff");
    expect(markup(true)).toContain("Credit balance is too low");
    // Group messages wait, but Chet may be busy with what the user just asked.
    expect(markup(true, "working")).toContain("codexVoiceAnalystPhase.working");
  });

  it("names a missing Antigravity CLI with the shared missing-runtime text", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={controller({
          readiness: {
            supported_modes: ["assistant", "persona"],
            analyst_runtime: "antigravity",
            analyst_runtime_available: false,
            realtime_credentials_available: true,
          },
        })}
        onClose={vi.fn()}
      />,
    );
    expect(html).toContain("codexVoiceAnalystRuntimeMissing");
  });

  it("shows Chet's own failed action once, even when it repeats the runtime problem", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen
        controller={controller({
          analystError: "codexVoiceAnalystRuntimeMissing",
          readiness: {
            supported_modes: ["assistant", "persona"],
            analyst_runtime: "antigravity",
            analyst_runtime_available: false,
            realtime_credentials_available: true,
          },
        })}
        onClose={vi.fn()}
      />,
    );
    expect(html.match(/codexVoiceAnalystRuntimeMissing/g)).toHaveLength(1);
    expect(html).toContain('role="alert"');
  });

  it("leaves a call's own failure to the call panel", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={controller({ phase: "failed", error: "CONTROL_STREAM_LOST" })}
        onClose={vi.fn()}
      />,
    );
    expect(html).not.toContain("CONTROL_STREAM_LOST");
    expect(html).not.toContain('role="alert"');
  });

  it("does not connect the hidden terminal below the lg breakpoint", () => {
    vi.stubGlobal("window", {
      matchMedia: vi.fn(() => ({
        matches: false,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
      })),
    });
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={controller({ analyst: readyAnalyst })}
        onClose={vi.fn()}
      />,
    );

    expect(html).toContain("embedded-analyst-terminal");
    expect(html).toContain('data-visible="false"');
  });

  it("presents one global console without a Focus Group surface", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={controller()}
        onClose={vi.fn()}
      />,
    );

    expect(html).toContain("chet.conversation");
    expect(html).toContain("chet.activity");
    // Editing stays with the title. No session menu is needed before launch.
    expect(html).toContain('aria-label="modals:chet.edit.menu"');
    expect(html).not.toContain('aria-label="actors:actorControls"');
    expect(html).not.toContain('aria-label="codexVoiceSettings"');
    // Calls start from the realtime voice's own entry, not from Chet's console.
    expect(html).not.toContain("chat:voiceTarget.start");
    expect(html).not.toContain("codexVoiceStop");
    expect(html).not.toContain("Alpha");
    expect(html).not.toContain("codexVoiceScope");
    expect(html).not.toContain("codexVoiceOpenTerminal");
  });

  it("names only Chet's runtime when it is not ready; the call's login stays with the call", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={controller({
          readiness: {
            supported_modes: ["assistant", "persona"],
            analyst_runtime: "claude",
            analyst_runtime_available: false,
            realtime_credentials_available: false,
          },
        })}
        onClose={vi.fn()}
      />,
    );
    expect(html).toContain("data-codex-voice-readiness");
    expect(html).toContain("codexVoiceAnalystRuntimeMissing");
    expect(html).not.toContain("codexVoiceCodexLoginRequired");
    expect(html).not.toContain("codexVoiceReadinessCall");
    expect(html.match(/codexVoiceOpenSettings/g)).toHaveLength(1);
  });

  it("keeps the embedded Analyst terminal collapsed and disconnected by default", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark
        isSmallScreen={false}
        controller={controller({
          phase: "listening",
          owned: true,
          isEngaged: true,
          analyst: readyAnalyst,
        })}
        onClose={vi.fn()}
      />,
    );

    // A running call keeps its controls in the call panel.
    expect(html).not.toContain('aria-label="codexVoiceMute"');
    expect(html).not.toContain("codexVoiceStop");
    expect(html).toContain("embedded-analyst-terminal");
    expect(html).toContain('data-visible="false"');
    expect(html).toContain("data-codex-voice-analyst-bar");
    expect(html).not.toContain("codexVoiceHideAnalyst");
    expect(html).not.toContain("External terminal diagnostics");
    expect(html).not.toContain("Alpha");
  });

  it("shows a call's lines saved to Chet's history, and nothing a member call keeps on the page", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={controller({
          conversation: [
            {
              id: "user",
              role: "user",
              text: "今天天气怎么样",
              final: true,
              callId: "c",
              save: "saved",
            },
            {
              id: "assistant",
              role: "assistant",
              text: "我来帮你查一下。",
              final: true,
              callId: "c",
              save: "saved",
            },
            {
              id: "member",
              role: "user",
              text: "让审查看一下",
              final: true,
              callId: "c",
              save: "not_saved",
            },
          ],
        })}
        onClose={vi.fn()}
      />,
    );

    expect(html).toContain("今天天气怎么样");
    expect(html).toContain("我来帮你查一下。");
    expect(html).not.toContain("让审查看一下");
  });

  it("shows a concise terminal placeholder before the first investigation", () => {
    const html = renderToStaticMarkup(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        chet={chetConversationStub()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={controller({
          analyst: { ...readyAnalyst, tui_ready: false, phase: "waiting" },
        })}
        onClose={vi.fn()}
      />,
    );

    expect(html).toContain("codexVoiceAnalystTerminalPending");
    expect(html).not.toContain("embedded-analyst-terminal");
  });
});
