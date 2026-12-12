// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { chetConversationStub, chetPanelSettingsProps } from "../../features/chet/chetTestSupport";
import type { ChetRequestItem } from "../../features/chet/chetTimeline";
import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";
import { useGroupStore, useUIStore } from "../../stores";
import type { GroupMeta } from "../../types";
import { CodexVoiceAnalystModal } from "./CodexVoiceAnalystModal";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api/chet", async (original) => ({
  ...(await original<typeof import("../../services/api/chet")>()),
  fetchChetUnattended: vi.fn(async () => ({ ok: true, result: { enabled: false, since: null } })),
}));
vi.mock("../../services/api/codexVoice", () => ({
  fetchVoicePreferences: vi.fn(async () => ({
    ok: true,
    result: {
      preferences: {
        revision: 0,
        groups: {},
        suppress_viewed: true,
        verbosity: "standard",
        style: "natural",
      },
    },
  })),
  fetchVoiceNotifications: vi.fn(async () => ({
    ok: true,
    result: { messages: [], pending_count: 0, unconfirmed_count: 0 },
  })),
}));
vi.mock("../../features/codexVoice/VoiceAnalystTerminal", () => ({
  VoiceAnalystTerminal: () => <div>embedded-analyst-terminal</div>,
}));
vi.mock("../../features/codexVoice/CodexVoiceAnalystSettings", () => ({
  CodexVoiceAnalystSettings: () => <div>analyst-settings</div>,
}));
// The renderer's own button is covered with MessageBubble; here only the routing matters.
vi.mock("../../components/LazyMarkdownRenderer", () => ({
  LazyMarkdownRenderer: ({
    content,
    onBringToTerminal,
  }: {
    content: string;
    onBringToTerminal?: (command: string) => void;
  }) => (
    <div>
      {content}
      {onBringToTerminal ? (
        <button type="button" data-bring onClick={() => onBringToTerminal("echo hi")}>
          bring
        </button>
      ) : null}
    </div>
  ),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

function controller(): CodexVoiceSessionController {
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
    endNotice: "",
    analystError: "",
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
    clearAnalystError: vi.fn(),
  };
}

// A completed answer to a message from Group `group`, or to a typed request.
function answered(group?: string): ChetRequestItem {
  return {
    kind: "request",
    id: "r1",
    source: group ? "group" : "text",
    createdAt: "2026-12-08T12:00:00Z",
    text: "how do I release?",
    context: group ? null : { group_id: "g1", group_title: "Ops", scope_key: null },
    state: "completed",
    outcome: { generation: "gen", turn_id: "t1", status: "completed", text: "run", error: "" },
    resultAt: "2026-12-08T12:01:00Z",
    outcomeShownLater: false,
    notStartedReason: "",
    sourceMissing: false,
    group: group
      ? {
          input: {
            group_id: group,
            group_generation: "g-gen",
            event_id: "ev1",
            sender: { kind: "user" },
            reply_to: null,
          },
          message: {
            status: "available",
            group_title: "Ops",
            sender_title: "Member",
            text: "how do I release?",
            sent_at: "2026-12-08T12:00:00Z",
            has_attachments: false,
            truncated: false,
            reply_event_id: null,
          },
        }
      : null,
  };
}

const initialGroups = useGroupStore.getState();
let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  localStorage.clear();
  useUIStore.setState({ isWebAdmin: true, webReadOnly: false });
  useGroupStore.setState({
    groups: [
      { group_id: "g1", title: "Ops" },
      { group_id: "g2", title: "Design" },
    ] as GroupMeta[],
    groupOrder: ["g1", "g2"],
    archivedGroupIds: [],
    selectedGroupId: "g2",
    groupDoc: null,
    actors: [],
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  document.body.innerHTML = "";
  useGroupStore.setState(initialGroups, true);
  localStorage.clear();
});

async function show(item: ChetRequestItem, open = vi.fn()) {
  const onClose = vi.fn();
  await act(async () =>
    root.render(
      <CodexVoiceAnalystModal
        {...chetPanelSettingsProps()}
        isOpen
        isDark={false}
        isSmallScreen={false}
        controller={controller()}
        chet={chetConversationStub({ items: [item] })}
        onClose={onClose}
        onOpenGroupTerminal={open}
      />,
    ),
  );
  return { open, onClose };
}

const bring = () => document.querySelector<HTMLButtonElement>("button[data-bring]");
const picker = () =>
  document.querySelector<HTMLButtonElement>("button[data-group-terminal-target-confirm]");

it("takes a command from an answer to a Group's message straight to that Group", async () => {
  const { open, onClose } = await show(answered("g1"));
  await act(async () => bring()!.click());
  expect(picker()).toBeNull();
  expect(open).toHaveBeenCalledWith("g1", "echo hi", expect.any(Function));
  // Chet closes only once navigation proceeds.
  expect(onClose).not.toHaveBeenCalled();
  await act(async () => open.mock.calls[0][2]());
  expect(onClose).toHaveBeenCalledTimes(1);
});

it("asks for the Group for a typed request, and keeps asking while navigation waits", async () => {
  const { open, onClose } = await show(answered());
  await act(async () => bring()!.click());
  expect(open).not.toHaveBeenCalled();
  await act(async () => picker()!.click());
  expect(open).toHaveBeenCalledWith("g2", "echo hi", expect.any(Function));
  // Unsaved edits hold navigation: Chet and the picker stay until it proceeds.
  expect(picker()).not.toBeNull();
  expect(onClose).not.toHaveBeenCalled();
  await act(async () => open.mock.calls[0][2]());
  expect(picker()).toBeNull();
  expect(onClose).toHaveBeenCalledTimes(1);
});

it("asks for the Group when the one the message came from is no longer listed", async () => {
  const { open } = await show(answered("g-gone"));
  await act(async () => bring()!.click());
  expect(open).not.toHaveBeenCalled();
  expect(picker()).not.toBeNull();
});

it("offers nothing to a reader who cannot open a terminal", async () => {
  useUIStore.setState({ isWebAdmin: false });
  await show(answered("g1"));
  expect(bring()).toBeNull();
});

it("offers nothing while there is no Group to take a command", async () => {
  useGroupStore.setState({ groups: [], groupOrder: [], selectedGroupId: "" });
  await show(answered());
  expect(bring()).toBeNull();
});
