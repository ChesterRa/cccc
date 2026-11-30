// @vitest-environment happy-dom

import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type {
  LedgerEvent,
  PresentationMessageRef,
  TaskMessageRef,
  VoiceDocumentMessageRef,
} from "../../types";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { defaultValue?: string }) => options?.defaultValue || key,
  }),
}));

import { MessageReplyQuote } from "./MessageReplyQuote";
import { MessageReferenceSections } from "./MessageReferenceSections";

describe("MessageReferenceSections", () => {
  let host: HTMLDivElement;
  let root: Root;

  beforeEach(() => {
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("renders complete document paths and preserves interactive reference callbacks", async () => {
    const event: LedgerEvent = { id: "event-1", kind: "message" };
    const presentationRef: PresentationMessageRef = {
      kind: "presentation_ref",
      slot_id: "slot-1",
      label: "Quarterly review",
    };
    const documentPath = `docs/voice-secretary/${"nested/".repeat(20)}meeting-notes.md`;
    const voiceDocumentRef: VoiceDocumentMessageRef = {
      kind: "voice_document_ref",
      group_id: "group-a",
      document_id: "doc-a",
      document_path: documentPath,
      title: "Meeting notes",
    };
    const taskRef: TaskMessageRef = {
      kind: "task_ref",
      task_id: "task-1",
      title: "Publish release",
      status: "active",
    };
    const onOpenPresentationRef = vi.fn();
    const onOpenTaskRef = vi.fn();

    await act(async () => {
      root.render(
        <MessageReferenceSections
          event={event}
          presentationRefs={[presentationRef]}
          voiceDocumentRefs={[voiceDocumentRef]}
          taskRefs={[taskRef]}
          taskById={new Map()}
          sectionClassName="reference-section"
          onOpenPresentationRef={onOpenPresentationRef}
          onOpenTaskRef={onOpenTaskRef}
        />,
      );
    });

    const documentChip = Array.from(host.querySelectorAll("[title]")).find(
      (element) => element.getAttribute("title") === documentPath,
    );
    expect(documentChip?.textContent).toContain("Meeting notes");
    expect(documentChip?.getAttribute("title")).toBe(documentPath);

    const buttons = host.querySelectorAll("button");
    await act(async () => buttons[0]?.click());
    await act(async () => buttons[1]?.click());
    expect(onOpenPresentationRef).toHaveBeenCalledWith(presentationRef, event, 0);
    expect(onOpenTaskRef).toHaveBeenCalledWith(taskRef, event);
  });

  it("lets long task chips shrink instead of forcing horizontal overflow", async () => {
    const event: LedgerEvent = { id: "event-1", kind: "message" };
    const taskRef: TaskMessageRef = {
      kind: "task_ref",
      task_id: "T001",
      title: `Tighten the empty states ${"visible ".repeat(20)}`,
      status: "active",
    };
    const renderRefs = (foreignCopy: boolean) =>
      root.render(
        <MessageReferenceSections
          event={event}
          presentationRefs={[]}
          voiceDocumentRefs={[]}
          taskRefs={[taskRef]}
          taskById={new Map()}
          foreignCopy={foreignCopy}
          sectionClassName="reference-section"
        />,
      );

    await act(async () => renderRefs(false));
    const interactive = host.querySelector("button");
    expect(interactive?.className).toContain("min-w-0");
    expect(interactive?.className).toContain("max-w-full");
    expect(interactive?.firstElementChild?.className).toContain("min-w-0");
    expect(interactive?.firstElementChild?.className).toContain("truncate");

    await act(async () => renderRefs(true));
    const foreign = host.querySelector("[data-foreign-task-ref]");
    expect(foreign?.className).toContain("min-w-0");
    expect(foreign?.className).toContain("max-w-full");
    expect(foreign?.firstElementChild?.className).toContain("min-w-0");
    expect(foreign?.firstElementChild?.className).toContain("truncate");
  });

  it("distinguishes repeated presentation references by their position", async () => {
    const event: LedgerEvent = { id: "event-1", kind: "message" };
    const ref: PresentationMessageRef = { kind: "presentation_ref", slot_id: "slot-1" };
    const open = vi.fn();
    await act(async () =>
      root.render(
        <MessageReferenceSections
          event={event}
          presentationRefs={[ref, ref]}
          voiceDocumentRefs={[]}
          taskRefs={[]}
          taskById={new Map()}
          sectionClassName="reference-section"
          onOpenPresentationRef={open}
        />,
      ),
    );
    const buttons = host.querySelectorAll("button");
    await act(async () => buttons[0].click());
    await act(async () => buttons[1].click());
    expect(open.mock.calls).toEqual([
      [ref, event, 0],
      [ref, event, 1],
    ]);
  });
  it("opens the replied message from the quote itself", async () => {
    const onOpenReplyTarget = vi.fn();
    const onBubbleClick = vi.fn();
    const text = "Quoted context\n".repeat(20);
    await act(async () =>
      root.render(
        <div onClick={onBubbleClick}>
          <MessageReplyQuote
            text={text}
            replyToEventId="source-event"
            onOpenReplyTarget={onOpenReplyTarget}
          />
        </div>,
      ),
    );
    const buttons = host.querySelectorAll<HTMLButtonElement>("button");
    expect(buttons).toHaveLength(1);
    const quote = buttons[0];
    expect(quote.textContent).toBe(`jumpToRepliedMessage: ${text}`);
    expect(quote.getAttribute("title")).toBe("jumpToRepliedMessage");
    // The replied message holds the rest.
    expect(quote.querySelector(".line-clamp-2")).not.toBeNull();
    await act(async () => quote.click());
    expect(onOpenReplyTarget).toHaveBeenCalledExactlyOnceWith("source-event");
    expect(onBubbleClick).not.toHaveBeenCalled();
  });

  it("shows all of a quote without a known source as plain text", async () => {
    await act(async () => root.render(<MessageReplyQuote text="Quoted context" />));
    expect(host.querySelector("button")).toBeNull();
    const quote = host.querySelector("[data-message-quote]");
    expect(quote?.textContent).toBe("Quoted context");
    // Nothing else leads to the rest of it, so none of it is cut off.
    expect(quote?.querySelector(".line-clamp-2")).toBeNull();
  });
});
