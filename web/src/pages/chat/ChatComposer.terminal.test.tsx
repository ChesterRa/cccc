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
  // Clicking it stands for starting a recording, which the real control reports this way.
  LazyVoiceSecretaryComposerControl: ({
    onCompactBlockChange,
  }: {
    onCompactBlockChange?: (blocked: boolean) => void;
  }) => <button onClick={() => onCompactBlockChange?.(true)}>voice</button>,
}));
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

function Harness({
  isSmallScreen = false,
  onCompactChange,
  onHoldChange,
  mode = "send",
  initialTokens = [],
  replyTarget = null,
  unavailableRecipients = [],
  sendInFlight = false,
  actors = [],
}: {
  actors?: Actor[];
  mode?: "send" | "request_reply" | "mail";
  initialTokens?: string[];
  replyTarget?: ReplyTarget;
  unavailableRecipients?: string[];
  sendInFlight?: boolean;
  isSmallScreen?: boolean;
  onCompactChange?: (state: { groupId: string; compact: boolean }) => void;
  onHoldChange?: (state: { groupId: string; held: boolean }) => void;
}) {
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [tokens, setTokens] = useState<string[]>(initialTokens);
  const noop = () => {};
  return (
    <ChatComposer
      isDark={false}
      isSmallScreen={isSmallScreen}
      onCompactChange={onCompactChange}
      onHoldChange={onHoldChange}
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
      composerFiles={[]}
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

it("keeps the full composer and its drag handle on a desktop, and reports it", async () => {
  const reports = vi.fn();
  const host = await mount({ onCompactChange: reports });
  expect(host.querySelector("footer")?.dataset.composerCompact).toBeUndefined();
  expect(host.querySelector('[role="separator"]')).not.toBeNull();
  expect(reports).toHaveBeenLastCalledWith({ groupId: "g", compact: false });
});

it("reports a hold while it records, so the terminals view keeps it in sight", async () => {
  const holds = vi.fn();
  const host = await mount({ onHoldChange: holds });
  expect(holds).toHaveBeenLastCalledWith({ groupId: "g", held: false });
  const voice = [...host.querySelectorAll("button")].find(
    (button) => button.textContent === "voice",
  )!;
  await act(async () => voice.click());
  expect(holds).toHaveBeenLastCalledWith({ groupId: "g", held: true });
});

it("collapses at once on a phone when a member key it gave focus to shows a terminal", async () => {
  const host = await mount({ isSmallScreen: true });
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
