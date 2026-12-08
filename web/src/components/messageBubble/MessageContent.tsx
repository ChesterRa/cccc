import { useState, type FocusEvent, type KeyboardEvent, type MouseEvent } from "react";
import { classNames } from "../../utils/classNames";
import type { MessageMentionToken, MessageTaskToken } from "../../utils/mentionHighlight";
import {
  messageLinkPreview,
  type MessageLinkPreview as Preview,
} from "../../utils/messageLinkPreview";
import { messageHrefPath } from "../../utils/messagePaths";
import { LazyMarkdownRenderer } from "../LazyMarkdownRenderer";
import { MessageLinkPreview } from "./MessageLinkPreview";
import { MessageMentionText } from "./MessageMentionText";
import { isModifiedClick } from "./messageMedia";
import type { MessagePathTarget } from "./messagePathContext";

function PlainMessageText({
  text,
  className,
  mentionTokens,
  taskTokens,
  pathRoot,
}: {
  text: string;
  className?: string;
  mentionTokens: readonly MessageMentionToken[];
  taskTokens?: readonly MessageTaskToken[];
  pathRoot?: string;
}) {
  return (
    <div
      className={classNames(
        "break-words whitespace-pre-wrap text-[var(--color-text-primary)] [overflow-wrap:anywhere]",
        className,
      )}
    >
      <MessageMentionText
        text={text}
        mentionTokens={mentionTokens}
        taskTokens={taskTokens}
        pathRoot={pathRoot}
      />
    </div>
  );
}

export function MessageContent(props: {
  fallbackText: string;
  shouldRenderMarkdown: boolean;
  isDark: boolean;
  mentionTokens: readonly MessageMentionToken[];
  taskTokens?: readonly MessageTaskToken[];
  /** Given when this message's file paths can open. */
  paths?: MessagePathTarget | null;
  /** Opens a task detail panel when an inline task ID is activated. */
  onOpenTask?: (taskId: string) => void;
  /** Lazily resolves the native tooltip text on hover/focus without baking titles into HTML. */
  getTaskTooltip?: (taskId: string) => string;
  /** Given when a single-line command in this message can go to the Group terminal. */
  onBringToTerminal?: (command: string) => void;
}) {
  const [preview, setPreview] = useState<Preview | null>(null);
  const pathAt = (target: EventTarget) =>
    (target as Element | null)?.closest("[data-message-path]")?.getAttribute("data-message-path");
  const taskElAt = (target: EventTarget) =>
    (target as Element | null)?.closest<HTMLElement>("[data-message-task]");
  const applyTaskTooltip = (target: EventTarget) => {
    if (!props.getTaskTooltip) return;
    const taskEl = taskElAt(target);
    const taskId = taskEl?.getAttribute("data-message-task");
    if (!taskEl || !taskId) return;
    const title = props.getTaskTooltip(taskId);
    if (taskEl.title !== title) taskEl.title = title;
  };
  const openInlineKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Enter" && event.key !== " ") return;
    const taskId = taskElAt(event.target)?.getAttribute("data-message-task");
    if (taskId) {
      event.preventDefault();
      props.onOpenTask?.(taskId);
      return;
    }
    const path = pathAt(event.target);
    if (!path) return;
    event.preventDefault();
    props.paths?.open(path);
  };
  const openLinkPreview = (event: MouseEvent<HTMLDivElement>) => {
    const taskId = taskElAt(event.target)?.getAttribute("data-message-task");
    if (taskId) {
      event.preventDefault();
      props.onOpenTask?.(taskId);
      return;
    }
    const path = pathAt(event.target);
    if (path) {
      props.paths?.open(path);
      return;
    }
    if (isModifiedClick(event)) return;
    const href = (event.target as Element | null)?.closest("a[href]")?.getAttribute("href") || "";
    if (!href) return;
    // Left to the browser, a link to a project file would replace CCCC.
    const linkedPath = props.paths && messageHrefPath(href, props.paths.rootPath);
    if (linkedPath) {
      event.preventDefault();
      props.paths?.open(linkedPath);
      return;
    }
    const next = messageLinkPreview(href);
    if (!next) return;
    event.preventDefault();
    setPreview(next);
  };
  const handleMouseOver = (event: MouseEvent<HTMLDivElement>) => applyTaskTooltip(event.target);
  const handleFocus = (event: FocusEvent<HTMLDivElement>) => applyTaskTooltip(event.target);
  const plainText = (
    <PlainMessageText
      text={props.fallbackText}
      className="max-w-full"
      mentionTokens={props.mentionTokens}
      taskTokens={props.taskTokens}
      pathRoot={props.paths?.rootPath}
    />
  );
  return (
    <>
      {/* Layout stays the content's own; this element only hears clicks and hover on its inline links. */}
      <div
        className="contents"
        data-message-content
        onClick={openLinkPreview}
        onKeyDown={openInlineKey}
        onMouseOver={handleMouseOver}
        onFocus={handleFocus}
      >
        {props.shouldRenderMarkdown ? (
          <LazyMarkdownRenderer
            content={props.fallbackText}
            isDark={props.isDark}
            invertText={false}
            enableMermaid
            className="max-w-full break-words text-[var(--color-text-primary)] [overflow-wrap:anywhere]"
            mentionTokens={props.mentionTokens}
            taskTokens={props.taskTokens}
            pathRoot={props.paths?.rootPath}
            onBringToTerminal={props.onBringToTerminal}
            fallback={plainText}
          />
        ) : (
          plainText
        )}
      </div>
      {/* Outside that element: clicks in a portal still bubble to its React parent. */}
      {preview ? (
        <MessageLinkPreview
          preview={preview}
          isDark={props.isDark}
          onClose={() => setPreview(null)}
        />
      ) : null}
    </>
  );
}
