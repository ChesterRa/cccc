// @vitest-environment happy-dom
import { act, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { useComposerStore } from "../../stores/useComposerStore";
import { COMPOSER_SEND_KEY_STORAGE_KEY } from "../../stores/composerSendKey";
import { useGroupStore } from "../../stores";
import type { LedgerEvent } from "../../types";
import { ChatComposer } from "./ChatComposer";
import type { ComposerMentionSuggestion } from "./chatMentionSuggestions";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    // Show an interpolated shortcut so a label naming the send key can be checked.
    t: (key: string, args?: { shortcut?: string }) =>
      args?.shortcut ? `${key}(${args.shortcut})` : key,
  }),
}));
vi.mock("./LazyVoiceSecretaryComposerControl", () => ({
  LazyVoiceSecretaryComposerControl: () => null,
}));
const taskIndex = vi.hoisted(() => {
  const task = { id: "T005", title: "Task five", status: "active" };
  const entries = [task];
  const byId = new Map([[task.id, task]]);
  return vi.fn((_groupId: string, enabled: boolean) => ({ ready: enabled, entries, byId }));
});
vi.mock("../../hooks/chat/useGroupTaskIndex", () => ({ useGroupTaskIndex: taskIndex }));

const spies = {
  send: vi.fn(),
  cancelReply: vi.fn(),
  showMentionMenu: vi.fn(),
  mentionIndex: vi.fn(),
};
const peer: ComposerMentionSuggestion = { kind: "agent", value: "peer1", label: "peer1" };
const otherGroup: ComposerMentionSuggestion = { kind: "group", value: "other", label: "T5 Group" };
const sent: LedgerEvent = {
  id: "e1",
  kind: "chat.message",
  by: "user",
  ts: "2026-10-29T00:00:00Z",
  data: { text: "an earlier message" },
} as LedgerEvent;

function Harness({
  mentionMenu = false,
  noMentionSuggestions = false,
  connectMentionStatus,
  sendInFlight = false,
  taskMentionFilter,
  prefixOnlyDraft = false,
  files = [],
}: {
  mentionMenu?: boolean;
  noMentionSuggestions?: boolean;
  connectMentionStatus?: "loading" | "incomplete";
  sendInFlight?: boolean;
  taskMentionFilter?: string;
  prefixOnlyDraft?: boolean;
  files?: File[];
}) {
  const composerRef = useRef<HTMLTextAreaElement>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [tokens, setTokens] = useState<string[]>([]);
  const noop = () => {};
  return (
    <ChatComposer
      isDark={false}
      isSmallScreen={false}
      selectedGroupId="g"
      actors={[]}
      recentMessages={[sent]}
      destGroupId="g"
      setDestGroupId={noop}
      composerGroupSettled
      busy=""
      sendInFlight={sendInFlight}
      replyTarget={null}
      onCancelReply={spies.cancelReply}
      quotedPresentationRef={null}
      onClearQuotedPresentationRef={noop}
      quotedVoiceDocumentRef={null}
      onQuoteVoiceDocumentRef={noop}
      onClearQuotedVoiceDocumentRef={noop}
      toTokens={tokens}
      onToggleRecipient={(token) => setTokens([token])}
      onClearRecipients={() => setTokens([])}
      composerFiles={files}
      onRemoveComposerFile={noop}
      appendComposerFiles={noop}
      fileInputRef={fileInputRef}
      composerRef={composerRef}
      setComposerText={useComposerStore.getState().setComposerText}
      prefixOnlyDraft={prefixOnlyDraft}
      messageMode="send"
      setMessageMode={noop}
      onSendMessage={spies.send}
      showMentionMenu={mentionMenu}
      setShowMentionMenu={spies.showMentionMenu}
      mentionSuggestions={
        mentionMenu && !noMentionSuggestions
          ? [taskMentionFilter === undefined ? peer : otherGroup]
          : []
      }
      taskMentionFilter={taskMentionFilter}
      connectMentionStatus={connectMentionStatus}
      mentionSelectedIndex={0}
      setMentionSelectedIndex={spies.mentionIndex}
      setMentionFilter={noop}
      setMentionKind={noop}
      setMentionActorScope={noop}
      setMentionTargetGroupId={noop}
      composerGroupMentionTokens={[]}
      setComposerGroupMentionTokens={useComposerStore.getState().setComposerGroupMentionTokens}
      composerAgentMentionTokens={[]}
      setComposerAgentMentionTokens={useComposerStore.getState().setComposerAgentMentionTokens}
      slashCommands={[
        { name: "plan", command: "/plan", capabilityId: "builtin", sourceType: "builtin_command" },
      ]}
    />
  );
}

// Chrome and Firefox mark keys inside a composition with isComposing; Safari
// can confirm a composition with key "Enter" and only keyCode 229 to show it.
const COMPOSING = [
  { label: "isComposing", isComposing: true, keyCode: 0 },
  { label: "keyCode 229", isComposing: false, keyCode: 229 },
];

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const originalRefreshSettings = useGroupStore.getState().refreshSettings;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useGroupStore.setState({ refreshSettings: async () => {} });
  for (const spy of Object.values(spies)) spy.mockClear();
  taskIndex.mockClear();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  useGroupStore.setState({ refreshSettings: originalRefreshSettings });
  useComposerStore.setState({
    composerText: "",
    composerGroupMentionTokens: [],
    composerAgentMentionTokens: [],
  });
  host.remove();
});

async function render(
  text: string,
  mentionMenu = false,
  noMentionSuggestions = false,
  connectMentionStatus?: "loading" | "incomplete",
) {
  useComposerStore.setState({ composerText: text });
  await act(async () =>
    root.render(
      <Harness
        mentionMenu={mentionMenu}
        noMentionSuggestions={noMentionSuggestions}
        connectMentionStatus={connectMentionStatus}
      />,
    ),
  );
  return host.querySelector("textarea")!;
}

async function type(textarea: HTMLTextAreaElement, value: string, input: InputEventInit = {}) {
  const setValue = Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!;
  await act(async () => {
    setValue.call(textarea, value);
    textarea.dispatchEvent(new InputEvent("input", { ...input, bubbles: true }));
  });
}

async function press(
  textarea: HTMLTextAreaElement,
  key: string,
  {
    isComposing = false,
    keyCode = 0,
    ctrlKey = false,
    metaKey = false,
    shiftKey = false,
    altKey = false,
  } = {},
) {
  const event = new KeyboardEvent("keydown", {
    key,
    isComposing,
    ctrlKey,
    metaKey,
    shiftKey,
    altKey,
    bubbles: true,
    cancelable: true,
  });
  Object.defineProperty(event, "keyCode", { value: keyCode });
  await act(async () => textarea.dispatchEvent(event));
  return event.defaultPrevented;
}

const composerText = () => useComposerStore.getState().composerText;

it.each(COMPOSING)(
  "leaves the slash menu's keys to the input method ($label)",
  async (composing) => {
    const textarea = await render("");
    await type(textarea, "/");
    expect(host.textContent).toContain("/plan");
    for (const key of ["ArrowDown", "Tab", "Enter", "Escape"]) {
      expect(await press(textarea, key, composing)).toBe(false);
    }
    expect(composerText()).toBe("/");
    expect(host.textContent).toContain("/plan");

    await press(textarea, "Enter");
    expect(composerText()).toBe("/plan ");
  },
);

it.each(COMPOSING)(
  "leaves the mention menu's keys to the input method ($label)",
  async (composing) => {
    const textarea = await render("@pe", true);
    for (const key of ["ArrowDown", "ArrowUp", "Tab", "Enter", "Escape"]) {
      expect(await press(textarea, key, composing)).toBe(false);
    }
    expect(spies.mentionIndex).not.toHaveBeenCalled();
    expect(spies.showMentionMenu).not.toHaveBeenCalled();
    expect(composerText()).toBe("@pe");

    await press(textarea, "Enter");
    expect(spies.showMentionMenu).toHaveBeenCalledWith(false);
    expect(composerText()).toBe("@peer1 ");
  },
);

it("leaves Group options during composition, then inserts a selected task as plain text", async () => {
  useComposerStore.setState({ composerText: "Check #T5" });
  await act(async () => root.render(<Harness mentionMenu taskMentionFilter="T5" />));
  const textarea = host.querySelector("textarea")!;
  const options = () =>
    [...host.querySelectorAll('[role="option"]')].map((node) => node.textContent);
  expect(options()).toEqual(["T005Task fivetaskRefStateActive", "#T5 Group"]);
  await act(async () =>
    textarea.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true })),
  );
  expect(options()).toEqual(["#T5 Group"]);
  await act(async () =>
    textarea.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })),
  );
  expect(options()[0]).toContain("T005");
  textarea.setSelectionRange(textarea.value.length, textarea.value.length);
  expect(await press(textarea, "Enter")).toBe(true);
  expect(composerText()).toBe("Check T005 ");
  expect(useComposerStore.getState().composerGroupMentionTokens).toEqual([]);
  expect(spies.send).not.toHaveBeenCalled();
});

it("scrolls the task backdrop with the textarea and keeps unknown IDs plain", async () => {
  const draft = "A long draft\n".repeat(20) + "关于 T005：T999";
  const textarea = await render(draft);
  expect(taskIndex).toHaveBeenLastCalledWith("g", true);
  const mirror = host.querySelector<HTMLElement>("[data-composer-mention-overlay]")!;
  expect(mirror.textContent).toBe(draft);
  expect(mirror.querySelector("[data-composer-task]")?.textContent).toBe("T005");
  expect(mirror.querySelectorAll("[data-composer-task]")).toHaveLength(1);
  await act(async () => {
    textarea.scrollTop = 64;
    textarea.dispatchEvent(new Event("scroll"));
  });
  expect(mirror.firstElementChild?.getAttribute("style")).toContain("translateY(-64px)");
  expect(textarea.value).toBe(draft);
});

it("leaves composition and undo to the native textarea while showing a task backdrop", async () => {
  const textarea = await render("关于 T005：");
  expect(host.querySelector("[data-composer-task]")?.textContent).toBe("T005");
  await act(async () =>
    textarea.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true })),
  );
  await type(textarea, "关于 T005：正在核对", {
    inputType: "insertCompositionText",
    isComposing: true,
  });
  expect(textarea.value).toBe("关于 T005：正在核对");
  expect(composerText()).toBe(textarea.value);
  expect(await press(textarea, "Enter", { isComposing: true })).toBe(false);
  expect(spies.send).not.toHaveBeenCalled();
  await act(async () =>
    textarea.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true })),
  );
  expect(await press(textarea, "z", { ctrlKey: true })).toBe(false);
  await type(textarea, "", { inputType: "historyUndo" });
  expect(composerText()).toBe("");
  expect(host.querySelector("[data-composer-task]")).toBeNull();
});

it("blocks a bare task prefix on the button and shortcut but lets an attachment through", async () => {
  useComposerStore.setState({ composerText: "Re T005: " });
  await act(async () => root.render(<Harness prefixOnlyDraft />));
  const textarea = host.querySelector("textarea")!;
  const primary = host.querySelector<HTMLButtonElement>("[data-composer-send-primary]")!;
  expect(primary.disabled).toBe(true);
  await press(textarea, "Enter", { ctrlKey: true });
  expect(spies.send).not.toHaveBeenCalled();
  const files = [new File(["notes"], "notes.txt", { type: "text/plain" })];
  await act(async () => root.render(<Harness prefixOnlyDraft files={files} />));
  expect(primary.disabled).toBe(false);
  await press(textarea, "Enter", { ctrlKey: true });
  expect(spies.send).toHaveBeenCalledOnce();
});

it.each(COMPOSING)(
  "does not send or cancel a reply while composing ($label)",
  async (composing) => {
    const textarea = await render("hello");
    expect(await press(textarea, "Enter", { ...composing, ctrlKey: true })).toBe(false);
    expect(await press(textarea, "Enter", { ...composing, metaKey: true })).toBe(false);
    await press(textarea, "Escape", composing);
    expect(spies.send).not.toHaveBeenCalled();
    expect(spies.cancelReply).not.toHaveBeenCalled();

    await press(textarea, "Escape");
    expect(spies.cancelReply).toHaveBeenCalledOnce();
    await press(textarea, "Enter", { ctrlKey: true });
    expect(spies.send).toHaveBeenCalledOnce();
  },
);

it("sends only with Ctrl or Cmd held, never on a bare Enter", async () => {
  const textarea = await render("hello");
  expect(await press(textarea, "Enter")).toBe(false);
  expect(spies.send).not.toHaveBeenCalled();
  expect(await press(textarea, "Enter", { ctrlKey: true })).toBe(true);
  expect(await press(textarea, "Enter", { metaKey: true })).toBe(true);
  expect(spies.send).toHaveBeenCalledTimes(2);
});

it("shows an in-flight send without blocking draft editing or message options", async () => {
  useComposerStore.setState({ composerText: "next draft" });
  await act(async () => root.render(<Harness sendInFlight />));
  const textarea = host.querySelector("textarea")!;
  const primary = host.querySelector<HTMLButtonElement>("[data-composer-send-primary]")!;
  const options = host.querySelector<HTMLButtonElement>("[data-composer-send-options]")!;
  expect(primary.disabled).toBe(true);
  expect(primary.getAttribute("aria-label")).toBe("sending");
  expect(options.disabled).toBe(false);
  expect(textarea.disabled).toBe(false);
  await type(textarea, "updated draft");
  await press(textarea, "Enter", { ctrlKey: true });
  expect(spies.send).not.toHaveBeenCalled();
  expect(composerText()).toBe("updated draft");

  await act(async () => root.render(<Harness />));
  expect(primary.disabled).toBe(false);
  await press(textarea, "Enter", { ctrlKey: true });
  expect(spies.send).toHaveBeenCalledOnce();
});

it.each(COMPOSING)("does not recall history while composing ($label)", async (composing) => {
  const textarea = await render("");
  expect(await press(textarea, "ArrowUp", composing)).toBe(false);
  expect(composerText()).toBe("");

  expect(await press(textarea, "ArrowUp")).toBe(true);
  expect(composerText()).toBe("an earlier message");
});

it.each([undefined, "loading", "incomplete"] as const)(
  "sends with the shortcut when there are no options (%s)",
  async (status) => {
    const textarea = await render("Ask @nobody", true, true, status);
    expect(await press(textarea, "Enter")).toBe(false);
    expect(await press(textarea, "Enter", { ctrlKey: true })).toBe(true);
    expect(await press(textarea, "Enter", { metaKey: true })).toBe(true);
    expect(spies.send).toHaveBeenCalledTimes(2);
  },
);

describe("with Enter chosen as the send key", () => {
  beforeEach(() => localStorage.setItem(COMPOSER_SEND_KEY_STORAGE_KEY, "enter"));
  afterEach(() => localStorage.removeItem(COMPOSER_SEND_KEY_STORAGE_KEY));

  it("sends on a bare Enter and keeps Shift+Enter and Alt+Enter for new lines", async () => {
    const textarea = await render("hello");
    expect(await press(textarea, "Enter", { shiftKey: true })).toBe(false);
    expect(await press(textarea, "Enter", { altKey: true })).toBe(false);
    expect(spies.send).not.toHaveBeenCalled();
    expect(await press(textarea, "Enter")).toBe(true);
    expect(spies.send).toHaveBeenCalledOnce();
    // The modifier shortcut keeps sending too.
    expect(await press(textarea, "Enter", { ctrlKey: true })).toBe(true);
    expect(spies.send).toHaveBeenCalledTimes(2);
  });

  it.each(COMPOSING)(
    "leaves the confirming Enter to the input method ($label)",
    async (composing) => {
      const textarea = await render("你好");
      expect(await press(textarea, "Enter", composing)).toBe(false);
      expect(spies.send).not.toHaveBeenCalled();
    },
  );

  it("still lets a mention or slash pick take Enter", async () => {
    const textarea = await render("@pe", true);
    await press(textarea, "Enter");
    expect(spies.send).not.toHaveBeenCalled();
    expect(composerText()).toBe("@peer1 ");
  });

  it("does not intercept Enter for a numbered hash without matching Groups", async () => {
    useComposerStore.setState({ composerText: "PR #233" });
    await act(async () =>
      root.render(<Harness mentionMenu noMentionSuggestions taskMentionFilter="233" />),
    );
    expect(taskIndex).toHaveBeenLastCalledWith("g", false);
    expect(host.querySelector('[role="option"]')).toBeNull();
    expect(await press(host.querySelector("textarea")!, "Enter")).toBe(true);
    expect(spies.send).toHaveBeenCalledOnce();
    expect(composerText()).toBe("PR #233");
  });

  it("names Enter as the shortcut and remembers a change made in the menu", async () => {
    await render("hello");
    const primary = host.querySelector<HTMLButtonElement>("[data-composer-send-primary]")!;
    expect(primary.title).toBe("sendMessageWithShortcut(Enter)");
    await act(async () =>
      host.querySelector<HTMLButtonElement>("[data-composer-send-options]")!.click(),
    );
    const modEnter = document.querySelectorAll<HTMLButtonElement>(
      "[data-composer-send-key] button",
    )[1];
    await act(async () => modEnter.click());
    expect(localStorage.getItem(COMPOSER_SEND_KEY_STORAGE_KEY)).toBe("mod_enter");
    const textarea = host.querySelector("textarea")!;
    expect(await press(textarea, "Enter")).toBe(false);
    expect(spies.send).not.toHaveBeenCalled();
  });
});
