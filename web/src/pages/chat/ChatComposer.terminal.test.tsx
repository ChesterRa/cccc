// @vitest-environment happy-dom
import { act, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { useComposerStore } from "../../stores/useComposerStore";
import { useGroupStore, useUIStore } from "../../stores";
import type { Actor, ReplyTarget } from "../../types";
import { ChatComposer } from "./ChatComposer";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("./LazyVoiceSecretaryComposerControl", () => ({
  LazyVoiceSecretaryComposerControl: () => <button>voice</button>,
}));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

const tapSettled = () => act(() => new Promise<void>((done) => setTimeout(done, 400)));
const press = (type: "pointerdown" | "pointerup") =>
  act(async () => document.body.dispatchEvent(new Event(type, { bubbles: true })));
async function tapOutside() {
  await press("pointerdown");
  await press("pointerup");
  await tapSettled();
}

function Harness({
  terminalCompact = true,
  onCompactChange,
  mode = "send",
  initialTokens = [],
  replyTarget = null,
  unavailableRecipients = [],
  sendInFlight = false,
  actors = [],
  files = [],
}: {
  actors?: Actor[];
  files?: File[];
  mode?: "send" | "request_reply" | "mail";
  initialTokens?: string[];
  replyTarget?: ReplyTarget;
  unavailableRecipients?: string[];
  sendInFlight?: boolean;
  terminalCompact?: boolean;
  onCompactChange?: (state: { groupId: string; compact: boolean }) => void;
}) {
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [tokens, setTokens] = useState<string[]>(initialTokens);
  const noop = () => {};
  return (
    <ChatComposer
      isDark={false}
      isSmallScreen={false}
      terminalCompact={terminalCompact}
      onCompactChange={onCompactChange}
      selectedGroupId="g"
      actors={actors}
      destGroupId="g"
      setDestGroupId={noop}
      composerGroupSettled
      busy=""
      sendInFlight={sendInFlight}
      replyTarget={replyTarget}
      onCancelReply={noop}
      quotedPresentationRef={null}
      onClearQuotedPresentationRef={noop}
      quotedVoiceDocumentRef={null}
      onQuoteVoiceDocumentRef={noop}
      onClearQuotedVoiceDocumentRef={noop}
      toTokens={tokens}
      unavailableRecipients={unavailableRecipients}
      onToggleRecipient={(token) =>
        setTokens((current) => (current.includes(token) ? [] : [token]))
      }
      onClearRecipients={() => setTokens([])}
      composerFiles={files}
      onRemoveComposerFile={noop}
      appendComposerFiles={noop}
      fileInputRef={fileInputRef}
      composerRef={composerRef}
      setComposerText={useComposerStore.getState().setComposerText}
      prefixOnlyDraft={false}
      messageMode={mode}
      setMessageMode={noop}
      onSendMessage={noop}
      showMentionMenu={false}
      setShowMentionMenu={noop}
      mentionSuggestions={[]}
      mentionSelectedIndex={0}
      setMentionSelectedIndex={noop}
      setMentionFilter={noop}
      setMentionKind={noop}
      setMentionActorScope={noop}
      setMentionTargetGroupId={noop}
      composerGroupMentionTokens={[]}
      setComposerGroupMentionTokens={noop}
      composerAgentMentionTokens={[]}
      setComposerAgentMentionTokens={noop}
      slashCommands={[]}
    />
  );
}

let cleanup: (() => Promise<void>) | null = null;
afterEach(async () => {
  await cleanup?.();
  cleanup = null;
  useComposerStore.getState().setComposerText("");
});

async function mount(props: Parameters<typeof Harness>[0] = {}) {
  // The composer loads Group settings when none are known; these tests need none.
  const originalRefreshSettings = useGroupStore.getState().refreshSettings;
  useGroupStore.setState({ refreshSettings: async () => {} });
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => root.render(<Harness {...props} />));
  cleanup = async () => {
    await act(async () => root.unmount());
    host.remove();
    useGroupStore.setState({ refreshSettings: originalRefreshSettings });
  };
  return host;
}

it("collapses to one row on a desktop in the terminal view and reports it", async () => {
  const reports = vi.fn();
  const host = await mount({ onCompactChange: reports });
  expect(host.querySelector("footer")?.dataset.composerCompact).toBe("true");
  expect(reports).toHaveBeenLastCalledWith({ groupId: "g", compact: true });
  // The drag handle would fight the terminal layout, so the terminal view has none.
  expect(host.querySelector('[role="separator"]')).toBeNull();
});

it("expands when used, reports it, and collapses again after an outside tap", async () => {
  const reports = vi.fn();
  const host = await mount({ onCompactChange: reports });
  const textarea = host.querySelector("textarea")!;
  await act(async () => textarea.focus());
  expect(host.querySelector("footer")?.dataset.composerCompact).toBeUndefined();
  expect(reports).toHaveBeenLastCalledWith({ groupId: "g", compact: false });

  await act(async () => textarea.blur());
  await tapOutside();
  expect(host.querySelector("footer")?.dataset.composerCompact).toBe("true");
  expect(reports).toHaveBeenLastCalledWith({ groupId: "g", compact: true });
});

it("keeps the placeholder beside the recipient chip while collapsed, and the typing hint once open", async () => {
  const peer = { id: "peer", title: "Claude_cccc_6039", role: "peer", runtime: "codex" } as Actor;
  const host = await mount({ actors: [peer], initialTokens: ["peer"] });
  const footer = host.querySelector("footer");
  const textarea = host.querySelector("textarea")!;
  expect(footer?.dataset.composerCompact).toBe("true");
  expect(footer?.querySelector(".compact-composer-recipients")?.textContent).toBe(
    "Claude_cccc_6039",
  );
  // The text box's own placeholder sits after the chip; the typing hint, which covers the
  // whole input box, is not drawn over it.
  expect(textarea.getAttribute("placeholder")).toBe("messagePlaceholderDesktop");
  await act(async () => textarea.focus());
  expect(footer?.dataset.composerCompact).toBeUndefined();
  expect(textarea.getAttribute("placeholder")).toBe("");
});

it("stays expanded while it holds a draft", async () => {
  const host = await mount();
  await act(async () => useComposerStore.getState().setComposerText("half a message"));
  expect(host.querySelector("footer")?.dataset.composerCompact).toBeUndefined();
});

it("stays expanded while it holds files, so pasted or dropped ones stay in view", async () => {
  const host = await mount({ files: [new File(["x"], "notes.txt", { type: "text/plain" })] });
  expect(host.querySelector("footer")?.dataset.composerCompact).toBeUndefined();
});

it("keeps the full desktop composer and its drag handle outside the terminal view", async () => {
  const reports = vi.fn();
  const host = await mount({ terminalCompact: false, onCompactChange: reports });
  expect(host.querySelector("footer")?.dataset.composerCompact).toBeUndefined();
  expect(host.querySelector('[role="separator"]')).not.toBeNull();
  expect(reports).toHaveBeenLastCalledWith({ groupId: "g", compact: false });
});

it("collapses at once when a member key it gave focus to shows a terminal", async () => {
  const host = await mount();
  const textarea = host.querySelector("textarea")!;
  const key = document.createElement("button");
  document.body.appendChild(key);
  await act(async () => textarea.focus());
  expect(host.querySelector("footer")?.dataset.composerCompact).toBeUndefined();
  // The member key takes the focus; its click reveals the member, well within the tap delay.
  await act(async () => key.focus());
  expect(host.querySelector("footer")?.dataset.composerCompact).toBeUndefined();
  await act(async () => useUIStore.getState().revealTerminal("g", "actor-1"));
  expect(host.querySelector("footer")?.dataset.composerCompact).toBe("true");
  key.remove();
  useUIStore.setState({ terminalReveal: null });
});
