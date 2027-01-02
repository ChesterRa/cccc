// @vitest-environment happy-dom
import { act, useState, type ComponentProps } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { PendingReplyCard } from "./PendingReplyCard";
import type { ReplyDraft } from "../../features/pendingReplies/types";
import { PendingReplyEditingContext } from "./PendingReplyEditingContext";
import { setComposerSendKey } from "../../stores/composerSendKey";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: { reason?: string; choice?: string }) =>
      values?.reason
        ? `${key}: ${values.reason}`
        : values?.choice
          ? `${key}: ${values.choice}`
          : key,
  }),
}));

type Props = Omit<
  ComponentProps<typeof PendingReplyCard>,
  "draft" | "onDraftChange" | "groupId"
> & {
  groupId?: string;
  show?: boolean;
  onEditingChange?: (editorId: string, focused: boolean) => void;
};

const question = {
  options: [
    { id: "first", label: "First", consequence: "Fast" },
    { id: "second", label: "Second", consequence: "More work" },
  ],
  recommended: { option_id: "first", reason: "It is ready" },
};

function Harness({ show = true, onEditingChange, groupId = "g_test", ...props }: Props) {
  const [draft, setDraft] = useState<ReplyDraft>({ selection: null, text: "" });
  return (
    <PendingReplyEditingContext.Provider value={onEditingChange}>
      {show ? (
        <PendingReplyCard {...props} groupId={groupId} draft={draft} onDraftChange={setDraft} />
      ) : null}
    </PendingReplyEditingContext.Provider>
  );
}

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});
const render = (props: Props) => act(async () => root.render(<Harness {...props} />));
const submit = () => host.querySelector<HTMLButtonElement>('button[type="submit"]')!;
const radios = () => [...host.querySelectorAll<HTMLInputElement>('input[type="radio"]')];
const changeText = async (value: string) => {
  const input = host.querySelector<HTMLTextAreaElement>("textarea")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
      input,
      value,
    );
    input.dispatchEvent(new Event("input", { bubbles: true }));
  });
};

it("shows a recommendation without selecting it and submits only the chosen option", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  expect(host.textContent).toContain("pendingReply.recommended");
  expect(host.textContent).toContain("It is ready");
  expect(radios().every((radio) => !radio.checked)).toBe(true);
  expect(submit().disabled).toBe(true);

  await act(async () => radios()[1]!.click());
  expect(submit().disabled).toBe(false);
  await act(async () => submit().click());
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith({ kind: "option", id: "second" }, []);
});

it("shows one letter for a prefixed choice and submits its original ID", async () => {
  const onSubmit = vi.fn();
  await render({
    question: {
      options: [
        { id: "A", label: "A. Ship it" },
        { id: "B", label: "B: Wait" },
      ],
    },
    state: "pending",
    onSubmit,
  });
  const [ship, wait] = radios();
  expect(ship!.closest("label")?.textContent).toBe("A. Ship it");
  expect(wait!.closest("label")?.textContent).toBe("B. Wait");

  await act(async () => wait!.click());
  await act(async () => submit().click());
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith({ kind: "option", id: "B" }, []);
});

it("keeps Other text through row unmount and submits it without trimming", async () => {
  const onSubmit = vi.fn();
  const props = { question, state: "pending" as const, onSubmit };
  await render(props);
  await act(async () => radios()[2]!.click());
  await changeText("  自分の回答\n次の行  ");
  await render({ ...props, show: false });
  await render(props);
  expect(radios()[2]!.checked).toBe(true);
  expect(host.querySelector<HTMLTextAreaElement>("textarea")!.value).toBe("  自分の回答\n次の行  ");
  await act(async () => submit().click());
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith(
    { kind: "other", text: "  自分の回答\n次の行  " },
    [],
  );
});

it("supports a plain request and refuses a blank answer", async () => {
  const onSubmit = vi.fn();
  await render({ state: "pending", onSubmit });
  expect(radios()).toHaveLength(0);
  expect(submit().disabled).toBe(true);
  await changeText(" \n ");
  expect(submit().disabled).toBe(true);
  await changeText("\u0085");
  expect(submit().disabled).toBe(true);
  await changeText("\ufeff");
  expect(submit().disabled).toBe(false);
  await changeText("Reply");
  await act(async () => submit().click());
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith({ kind: "other", text: "Reply" }, []);
});

it("sends the Other answer with Ctrl+Enter or ⌘+Enter, not while an input method composes", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  await act(async () => radios()[2]!.click());
  const press = (init: KeyboardEventInit) =>
    act(async () => {
      host
        .querySelector("textarea")!
        .dispatchEvent(
          new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
        );
    });
  await press({ ctrlKey: true });
  expect(onSubmit).not.toHaveBeenCalled();
  await changeText("見送り");
  await press({});
  await press({ ctrlKey: true, isComposing: true });
  // Safari can report an input method's confirming Enter by keyCode 229 alone.
  await press({ ctrlKey: true, keyCode: 229 } as KeyboardEventInit);
  expect(onSubmit).not.toHaveBeenCalled();
  await press({ ctrlKey: true });
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith({ kind: "other", text: "見送り" }, []);
  await press({ metaKey: true });
  expect(onSubmit).toHaveBeenCalledTimes(2);
});

const pressEnterOn = (init: KeyboardEventInit) =>
  act(async () => {
    host
      .querySelector("textarea")!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
      );
  });

it("follows the composer send-key preference: bare Enter only in the enter preference", async () => {
  const onSubmit = vi.fn();
  await render({ state: "pending", onSubmit });
  await changeText("Reply");
  // Default preference: a bare Enter starts a new line, Ctrl+Enter sends.
  await pressEnterOn({});
  expect(onSubmit).not.toHaveBeenCalled();
  await pressEnterOn({ ctrlKey: true });
  expect(onSubmit).toHaveBeenCalledTimes(1);
});

it("sends on a bare Enter after a live switch to the enter preference, but not on Shift or Alt+Enter", async () => {
  const onSubmit = vi.fn();
  try {
    await render({ state: "pending", onSubmit });
    await changeText("Reply");
    // Mounted under the default preference, a bare Enter starts a new line.
    await pressEnterOn({});
    expect(onSubmit).not.toHaveBeenCalled();
    // Switching the preference reaches the mounted editor without a remount.
    await act(async () => setComposerSendKey("enter"));
    await pressEnterOn({ shiftKey: true });
    await pressEnterOn({ altKey: true });
    expect(onSubmit).not.toHaveBeenCalled();
    // An Enter ending input-method composition still belongs to it in this preference.
    await pressEnterOn({ isComposing: true });
    await pressEnterOn({ keyCode: 229 } as KeyboardEventInit);
    expect(onSubmit).not.toHaveBeenCalled();
    await pressEnterOn({});
    expect(onSubmit).toHaveBeenCalledExactlyOnceWith({ kind: "other", text: "Reply" }, []);
  } finally {
    setComposerSendKey("mod_enter");
  }
});

it("counts Unicode scalars without truncating an answer that exceeds the limit", async () => {
  const onSubmit = vi.fn();
  await render({ state: "pending", onSubmit });
  const atLimit = "🌸".repeat(4000);
  await changeText(atLimit);
  expect(submit().disabled).toBe(false);
  await changeText(`${atLimit}🌸`);
  expect(submit().disabled).toBe(true);
  expect(host.querySelector<HTMLTextAreaElement>("textarea")!.value).toBe(`${atLimit}🌸`);
  expect(host.querySelector('[role="alert"]')?.textContent).toContain("pendingReply.tooLong");
  expect(onSubmit).not.toHaveBeenCalled();
});

it("does not offer a second submission while sending or after closure", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  await act(async () => radios()[0]!.click());
  await render({ question, state: "pending", sending: true, onSubmit });
  expect(submit().disabled).toBe(true);
  expect(radios().every((radio) => radio.disabled)).toBe(true);

  for (const state of ["answered", "withdrawn", "unavailable", "unknown", "unsupported"] as const) {
    await render({ question, state, onSubmit });
    expect(host.querySelector('button[type="submit"]')).toBeNull();
    expect(host.querySelector('[role="status"]')?.textContent).toBe(`pendingReply.${state}`);
  }
  await render({ question, state: "pending", readOnly: true, onSubmit });
  expect(host.textContent).toBe("");
  expect(onSubmit).not.toHaveBeenCalled();
});

it("releases keyboard focus when a virtual row disappears or the request closes", async () => {
  const onSubmit = vi.fn();
  const onEditingChange = vi.fn();
  const props = { state: "pending" as const, onSubmit, onEditingChange };
  await render(props);
  await act(async () => host.querySelector<HTMLTextAreaElement>("textarea")!.focus());
  expect(onEditingChange).toHaveBeenCalledTimes(1);
  const editorId = onEditingChange.mock.calls[0]![0];
  expect(onEditingChange).toHaveBeenLastCalledWith(editorId, true);
  await render({ ...props, show: false });
  expect(onEditingChange).toHaveBeenLastCalledWith(editorId, false);

  await render(props);
  await act(async () => host.querySelector<HTMLTextAreaElement>("textarea")!.focus());
  const nextEditorId = onEditingChange.mock.calls.at(-1)![0];
  expect(onEditingChange).toHaveBeenLastCalledWith(nextEditorId, true);
  await render({ ...props, state: "withdrawn" });
  expect(onEditingChange).toHaveBeenLastCalledWith(nextEditorId, false);
});

it("keeps an in-progress draft visible when another person closes the request", async () => {
  const onSubmit = vi.fn();
  await render({ state: "pending", onSubmit, showRetainedDraft: true });
  await changeText("  My draft\nsecond line  ");
  await render({ state: "answered", onSubmit, showRetainedDraft: true });
  expect(host.textContent).toContain("pendingReply.retainedDraft");
  expect(host.textContent).toContain("  My draft\nsecond line  ");
  expect(host.querySelector('button[type="submit"]')).toBeNull();
});

it("keeps the focused editor usable while a fresh status is being checked", async () => {
  const onSubmit = vi.fn();
  await render({ state: "pending", onSubmit });
  await changeText("draft");
  const editor = host.querySelector<HTMLTextAreaElement>("textarea")!;
  await act(async () => editor.focus());
  await render({ state: "pending", checking: true, onSubmit });
  expect(document.activeElement).toBe(editor);
  expect(editor.disabled).toBe(false);
  expect(editor.value).toBe("draft");
  expect(submit().disabled).toBe(true);
  await render({ state: "pending", checking: false, onSubmit });
  expect(submit().disabled).toBe(false);
});

it("offers the existing chat reply for an unsupported source only when available", async () => {
  const onSubmit = vi.fn();
  const onUseComposer = vi.fn();
  await render({ state: "unsupported", onSubmit, onUseComposer });
  const button = host.querySelector<HTMLButtonElement>("button")!;
  expect(button.textContent).toBe("pendingReply.openComposer");
  await act(async () => button.click());
  expect(onUseComposer).toHaveBeenCalledOnce();
  expect(onSubmit).not.toHaveBeenCalled();
  await render({ state: "unsupported", onSubmit });
  expect(host.querySelector("button")).toBeNull();
});

it("adds the title block, in the product's existing words, while the question is open", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  expect(host.querySelector("form .lcd-ask-title")?.textContent).toBe("filterWaitingForYou");
  await render({ question, state: "pending", sending: true, onSubmit });
  // The button says it is sending; the title keeps its words instead of repeating that.
  expect(host.querySelector(".lcd-ask-title")?.textContent).toBe("filterWaitingForYou");
  expect(
    [...host.querySelectorAll("button")].filter((b) => b.textContent === "pendingReply.sending"),
  ).toHaveLength(1);
  await render({ question, state: "answered", onSubmit });
  expect(host.querySelector(".lcd-ask-title")).toBeNull();
  expect(host.querySelector("[data-pending-reply-closed]")?.textContent).toContain(
    "pendingReply.answered",
  );
});

it("drops the title while the 'Waiting for you' indicators are off", async () => {
  await render({ question, state: "pending", quiet: true, onSubmit: vi.fn() });
  expect(host.querySelector(".lcd-ask-title")).toBeNull();
  expect(host.querySelector("form")?.hasAttribute("data-pending-reply-quiet")).toBe(true);
  expect(radios()).toHaveLength(3);
});

it("keeps the action in the last row, enabled while the choices are locked", async () => {
  const onRetry = vi.fn();
  await render({ question, state: "pending", onSubmit: vi.fn() });
  // "Other" and the action share one row, which wraps instead of overlapping.
  const row = host.querySelector(".lcd-ask-other");
  expect(row?.querySelector('input[type="radio"]')).not.toBeNull();
  expect(row?.querySelector('.lcd-ask-action button[type="submit"]')).not.toBeNull();
  expect(host.querySelector("legend")?.className).toBe("sr-only");

  await act(async () => radios()[0]!.click());
  await render({ question, state: "pending", uncertain: true, onSubmit: vi.fn(), onRetry });
  const retry = host.querySelector<HTMLButtonElement>(".lcd-ask-other .lcd-ask-action button")!;
  expect(retry.textContent).toBe("pendingReply.retrySame");
  expect(radios().every((radio) => radio.disabled)).toBe(true);
  expect(retry.disabled).toBe(false);
  await act(async () => retry.click());
  expect(onRetry).toHaveBeenCalledOnce();

  await render({ question, state: "pending", onSubmit: vi.fn() });
  await act(async () => radios()[2]!.click());
  expect(host.querySelector(".lcd-ask-answer textarea")).not.toBeNull();
  expect(host.querySelector('.lcd-ask-answer button[type="submit"]')).not.toBeNull();
  expect(host.querySelector(".lcd-ask-other")).toBeNull();
});

it("names only the chosen letter, as the options stay listed above", async () => {
  const answered = { id: "second", label: "Second" };
  await render({ question, state: "answered", answeredOption: answered, onSubmit: vi.fn() });
  const closed = () => host.querySelector("[data-pending-reply-closed]")?.textContent;
  expect(closed()).toBe("pendingReply.answeredChoice: second");
});

it("grows the answer box with its text and fits it again when the box gets narrower", async () => {
  const observers: Array<() => void> = [];
  class ResizeObserverStub {
    constructor(callback: () => void) {
      observers.push(callback);
    }
    observe() {}
    disconnect() {}
  }
  vi.stubGlobal("ResizeObserver", ResizeObserverStub);
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    callback(0);
    return 1;
  });
  let natural = 60;
  let width = 300;
  const scrollHeight = vi
    .spyOn(HTMLTextAreaElement.prototype, "scrollHeight", "get")
    .mockImplementation(() => natural);
  const clientWidth = vi
    .spyOn(HTMLTextAreaElement.prototype, "clientWidth", "get")
    .mockImplementation(() => width);
  try {
    await render({ question: { options: [] }, state: "pending", onSubmit: vi.fn() });
    const box = host.querySelector<HTMLTextAreaElement>("textarea")!;
    expect(box.style.height).toBe("60px");
    natural = 140;
    await changeText("a long answer that wraps onto several lines");
    expect(box.style.height).toBe("140px");
    // The same text wraps onto more lines in a narrower box (a turned phone).
    natural = 200;
    width = 240;
    await act(async () => observers.forEach((notify) => notify()));
    expect(box.style.height).toBe("200px");
    // Its own height change does not count as a width change.
    natural = 260;
    await act(async () => observers.forEach((notify) => notify()));
    expect(box.style.height).toBe("200px");
  } finally {
    scrollHeight.mockRestore();
    clientWidth.mockRestore();
    vi.unstubAllGlobals();
  }
});

it("keeps the send key's words as its name and its own icon while sending starts", async () => {
  vi.useFakeTimers();
  try {
    await render({ question: { options: [] }, state: "pending", onSubmit: vi.fn() });
    const key = () => host.querySelector<HTMLButtonElement>("[data-ask-send]")!;
    expect(key().getAttribute("aria-label")).toBe("pendingReply.send");
    expect(key().getAttribute("title")).toBe("pendingReply.send");
    expect(key().querySelector("[data-ask-send-label]")?.textContent).toBe("pendingReply.send");
    expect(key().querySelector("[data-ask-send-mark] svg")).not.toBeNull();

    await render({ question: { options: [] }, state: "pending", sending: true, onSubmit: vi.fn() });
    expect(key().getAttribute("aria-label")).toBe("pendingReply.sending");
    expect(key().disabled).toBe(true);
    // A quick send never blinks to an empty key: the send mark stays for 250 ms.
    expect(key().querySelector("[data-ask-send-mark] .lcd-spinner")).toBeNull();
    await act(async () => vi.advanceTimersByTime(250));
    expect(key().querySelector("[data-ask-send-mark] .lcd-spinner[data-shown]")).not.toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

it("adds an optional note to a chosen option, apart from the words of Other", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  const addNote = () => host.querySelector<HTMLButtonElement>("[data-ask-add-note]");
  // No choice, no note key; a plain choice keeps the card as it was.
  expect(addNote()).toBeNull();
  await act(async () => radios()[0]!.click());
  expect(addNote()).not.toBeNull();
  expect(host.querySelector("textarea")).toBeNull();

  await act(async () => addNote()!.click());
  expect(addNote()).toBeNull();
  expect(host.querySelector("textarea")?.placeholder).toBe("pendingReply.notePlaceholder");
  // A blank note is no note.
  await changeText("   ");
  await act(async () => submit().click());
  expect(onSubmit).toHaveBeenLastCalledWith({ kind: "option", id: "first" }, []);

  await changeText("  Only after the review  ");
  // Changing the option keeps the note; Other has its own empty box.
  await act(async () => radios()[1]!.click());
  expect(host.querySelector("textarea")?.value).toBe("  Only after the review  ");
  await act(async () => radios()[2]!.click());
  expect(host.querySelector("textarea")?.value).toBe("");
  expect(submit().disabled).toBe(true);
  await act(async () => radios()[1]!.click());
  await act(async () => submit().click());
  expect(onSubmit).toHaveBeenLastCalledWith(
    { kind: "option", id: "second", note: "  Only after the review  " },
    [],
  );
});

it("holds back a note over the limit, as it does an answer", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  await act(async () => radios()[0]!.click());
  await act(async () => host.querySelector<HTMLButtonElement>("[data-ask-add-note]")!.click());
  await changeText("x".repeat(4001));
  expect(submit().disabled).toBe(true);
  expect(host.textContent).toContain("pendingReply.tooLong");
});

it("shows requester-removed text only for that cancel reason and offers Close on stuck cards", async () => {
  const onSubmit = vi.fn();
  const onCloseRequest = vi.fn();

  await render({
    question,
    state: "withdrawn",
    cancelReason: "requester_removed",
    onSubmit,
    onCloseRequest,
  });
  expect(host.querySelector('[role="status"] p')?.textContent).toBe(
    "pendingReply.requesterRemoved",
  );
  expect(host.querySelector("[data-pending-reply-close-request]")).toBeNull();

  await render({
    question,
    state: "withdrawn",
    cancelReason: "other_reason",
    onSubmit,
    onCloseRequest,
  });
  expect(host.querySelector('[role="status"] p')?.textContent).toBe("pendingReply.withdrawn");

  for (const state of ["unavailable", "requesterUnknown"] as const) {
    onCloseRequest.mockReset();
    await render({ question, state, onSubmit, onCloseRequest });
    const button = host.querySelector<HTMLButtonElement>("[data-pending-reply-close-request]")!;
    expect(button).not.toBeNull();
    expect(button.textContent).toBe("pendingReply.closeRequest");
    expect(button.disabled).toBe(false);
    await act(async () => button.click());
    expect(onCloseRequest).toHaveBeenCalledOnce();

    await render({
      question,
      state,
      closing: true,
      closeError: "pendingReply.closeFailed",
      onSubmit,
      onCloseRequest,
    });
    const busy = host.querySelector<HTMLButtonElement>("[data-pending-reply-close-request]")!;
    expect(busy.disabled).toBe(true);
    expect(busy.textContent).toBe("pendingReply.closing");
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("pendingReply.closeFailed");
  }

  for (const state of ["answered", "unknown", "unsupported"] as const) {
    await render({ question, state, onSubmit, onCloseRequest });
    expect(host.querySelector("[data-pending-reply-close-request]")).toBeNull();
  }
});

const paste = async (target: Element, data: { items?: unknown[]; files?: File[] }) => {
  const event = new Event("paste", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "clipboardData", {
    value: { items: data.items ?? [], files: data.files ?? [] },
  });
  await act(async () => {
    target.dispatchEvent(event);
  });
  return event;
};
const fileItem = (file: File) => ({ kind: "file", getAsFile: () => file });
const trayNames = () =>
  [...host.querySelectorAll("[data-composer-file-tray] [data-composer-file-preview]")].map((item) =>
    item.querySelector("[title]")?.getAttribute("title"),
  );

it("attaches pasted files to a note and sends them with the choice, leaving text pastes to the box", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  await act(async () => radios()[0]!.click());
  await act(async () => host.querySelector<HTMLButtonElement>("[data-ask-add-note]")!.click());
  const box = host.querySelector("textarea")!;
  const text = await paste(box, { items: [{ kind: "string", getAsFile: () => null }] });
  expect(text.defaultPrevented).toBe(false);
  expect(host.querySelector("[data-composer-file-tray]")).toBeNull();

  // Files can share a name, size, type and time and still differ, in one paste or across two:
  // each one pasted is kept, and a duplicate the user sees can be removed.
  const plan = new File(["plan"], "plan.txt", { type: "text/plain", lastModified: 1 });
  const twin = new File(["xyzw"], "plan.txt", { type: "text/plain", lastModified: 1 });
  const third = new File(["abcd"], "plan.txt", { type: "text/plain", lastModified: 1 });
  expect((await paste(box, { items: [fileItem(plan), fileItem(twin)] })).defaultPrevented).toBe(
    true,
  );
  await paste(box, { files: [third] });
  expect(trayNames()).toEqual(["plan.txt", "plan.txt", "plan.txt"]);
  // Files that go with the answer stay in view, with the note box, when the choice changes.
  await act(async () => radios()[1]!.click());
  expect(trayNames()).toEqual(["plan.txt", "plan.txt", "plan.txt"]);
  expect(host.querySelector("textarea")).not.toBeNull();
  await act(async () => submit().click());
  const [, sent] = onSubmit.mock.lastCall!;
  expect(onSubmit.mock.lastCall![0]).toEqual({ kind: "option", id: "second" });
  expect(sent).toHaveLength(3);
  expect((sent as File[]).every((file, at) => file === [plan, twin, third][at])).toBe(true);
});

it("attaches files from the picker beside a note or Other, as a phone cannot paste them", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  // A plain choice has no box, so no picker either.
  await act(async () => radios()[0]!.click());
  expect(host.querySelector("[data-attach-files]")).toBeNull();
  await act(async () => host.querySelector<HTMLButtonElement>("[data-ask-add-note]")!.click());
  const picker = host.querySelector<HTMLInputElement>("[data-attach-files-input]")!;
  const opened = vi.spyOn(picker, "click").mockImplementation(() => {});
  await act(async () => host.querySelector<HTMLButtonElement>("[data-attach-files]")!.click());
  expect(opened).toHaveBeenCalledTimes(1);
  const shot = new File(["png"], "screen.png", { type: "image/png" });
  await act(async () => {
    Object.defineProperty(picker, "files", { value: [shot], configurable: true });
    picker.dispatchEvent(new Event("change", { bubbles: true }));
  });
  expect(trayNames()).toEqual(["screen.png"]);
  // The same file can be chosen again once removed.
  expect(picker.value).toBe("");
  await act(async () => submit().click());
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith({ kind: "option", id: "first" }, [shot]);

  // Other has the same picker.
  await act(async () => radios()[2]!.click());
  expect(host.querySelector("[data-attach-files]")).not.toBeNull();
});

it("names a pasted folder, keeps the files beside it and takes the paste even when only a folder came", async () => {
  const { useUIStore } = await import("../../stores");
  await render({ question, state: "pending", onSubmit: vi.fn() });
  await act(async () => radios()[0]!.click());
  await act(async () => host.querySelector<HTMLButtonElement>("[data-ask-add-note]")!.click());
  const box = host.querySelector("textarea")!;
  const folderItem = (name: string) => ({
    kind: "file",
    getAsFile: () => new File([], name),
    webkitGetAsEntry: () => ({ isDirectory: true, name }),
  });
  const plan = new File(["plan"], "plan.txt");
  useUIStore.setState({ errorMsg: "" });
  // The text beside a folder must not be typed into the answer by the browser.
  const alone = await paste(box, {
    items: [{ kind: "string", getAsFile: () => null }, folderItem("pictures")],
  });
  expect(alone.defaultPrevented).toBe(true);
  expect(trayNames()).toEqual([]);
  expect(useUIStore.getState().errorMsg).toContain("pictures");

  useUIStore.setState({ errorMsg: "" });
  const mixed = await paste(box, { items: [folderItem("notes"), fileItem(plan)] });
  expect(mixed.defaultPrevented).toBe(true);
  expect(trayNames()).toEqual(["plan.txt"]);
  expect(useUIStore.getState().errorMsg).toContain("notes");
});

it("lets a file be removed before sending, but not while the answer is on its way", async () => {
  const onSubmit = vi.fn();
  await render({ state: "pending", onSubmit });
  await paste(host.querySelector("textarea")!, {
    items: [fileItem(new File(["a"], "a.txt")), fileItem(new File(["bb"], "b.txt"))],
  });
  expect(trayNames()).toEqual(["a.txt", "b.txt"]);
  const removes = () => [
    ...host.querySelectorAll<HTMLButtonElement>(
      '[data-composer-file-tray] button[aria-label="removeAttachment"]',
    ),
  ];
  await act(async () => removes()[0]!.click());
  expect(trayNames()).toEqual(["b.txt"]);
  await render({ state: "pending", sending: true, onSubmit });
  expect(trayNames()).toEqual(["b.txt"]);
  expect(removes()).toEqual([]);
});

it("keeps the note box a file held open when that file is removed", async () => {
  const onSubmit = vi.fn();
  await render({ question, state: "pending", onSubmit });
  await act(async () => radios()[2]!.click());
  await paste(host.querySelector("textarea")!, { items: [fileItem(new File(["a"], "a.txt"))] });
  // Choosing an option keeps the file, so its note box opens with it.
  await act(async () => radios()[0]!.click());
  expect(host.querySelector("[data-ask-add-note]")).toBeNull();
  await changeText("see the file");
  await act(async () =>
    host
      .querySelector<HTMLButtonElement>(
        '[data-composer-file-tray] button[aria-label="removeAttachment"]',
      )!
      .click(),
  );
  expect(trayNames()).toEqual([]);
  expect(host.querySelector("textarea")?.value).toBe("see the file");
  await act(async () => submit().click());
  expect(onSubmit).toHaveBeenLastCalledWith(
    { kind: "option", id: "first", note: "see the file" },
    [],
  );
});

it("lists the files of a draft kept after someone else closed the request", async () => {
  const onSubmit = vi.fn();
  await render({ state: "pending", onSubmit, showRetainedDraft: true });
  await paste(host.querySelector("textarea")!, { items: [fileItem(new File(["a"], "kept.txt"))] });
  await render({ state: "withdrawn", onSubmit, showRetainedDraft: true });
  expect(host.textContent).toContain("pendingReply.retainedDraft");
  expect(host.textContent).toContain("kept.txt");
  expect(host.querySelector("[data-composer-file-tray]")).toBeNull();
});
