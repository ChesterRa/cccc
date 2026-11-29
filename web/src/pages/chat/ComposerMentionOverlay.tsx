import { useMemo, type ReactNode } from "react";
import type {
  ComposerAgentMentionToken,
  ComposerGroupMentionToken,
} from "../../hooks/composerGroupMentions";
import { getActorAccentIndex } from "../../types";
import { classNames } from "../../utils/classNames";
import {
  findMessageLinkRanges,
  findMessageTaskRanges,
  type MessageTaskToken,
} from "../../utils/mentionHighlight";
import { findMessagePathRanges } from "../../utils/messagePaths";

// A draft is plain text. Skip common fenced code, inline code and Markdown links
// without parsing or rendering Markdown on each keystroke.
// Match the fence once and keep link delimiters out of the link contents so
// incomplete syntax does not make the regex repeatedly scan the draft.
const DRAFT_LITERAL =
  /^ {0,3}(?=(`{3,}|~{3,}))\1[^\n]*\n[\s\S]*?(?:^ {0,3}\1[ \t]*$|(?![\s\S]))|(`+)[^`\n]*\2|\[[^[\]\n]*\]\([^()\n]*\)/gm;

/** Marks the selected references behind the composer text, which stays in the textarea above. */
export function ComposerMentionOverlay({
  text,
  groupTokens,
  agentTokens,
  taskTokens,
  pathRoot,
  scrollTop,
  textLayout,
  minHeight,
  maxHeight,
  fontSize,
  lineHeight,
}: {
  text: string;
  groupTokens: readonly ComposerGroupMentionToken[];
  agentTokens: readonly ComposerAgentMentionToken[];
  taskTokens: readonly MessageTaskToken[];
  pathRoot?: string;
  scrollTop: number;
  textLayout: string;
  minHeight: string;
  maxHeight: string;
  fontSize: number;
  lineHeight: number;
}) {
  const content = useMemo(() => {
    const mentions = [
      ...groupTokens.map((token) => ({ ...token, kind: "group" as const, accent: undefined })),
      // Selectors such as @all have no name colour; an agent's tint matches its name.
      ...agentTokens.map((token) => ({
        ...token,
        kind: "agent" as const,
        accent: token.actorId.startsWith("@") ? undefined : getActorAccentIndex(token.actorId),
      })),
    ];
    const tasks = findMessageTaskRanges(text, taskTokens);
    const literalRanges = tasks.length
      ? [
          ...mentions,
          ...findMessageLinkRanges(text),
          ...findMessagePathRanges(text, pathRoot || ""),
          ...Array.from(text.matchAll(DRAFT_LITERAL), (match) => ({
            start: match.index,
            end: match.index + match[0].length,
          })),
        ]
      : [];
    const ranges = [
      ...mentions,
      ...tasks
        .filter(
          (task) =>
            !literalRanges.some((range) => task.start < range.end && range.start < task.end),
        )
        .map((task) => ({ ...task, kind: "task" as const })),
    ].sort((a, b) => a.start - b.start);
    const parts: ReactNode[] = [];
    let cursor = 0;
    for (const range of ranges) {
      if (range.start < cursor || range.end > text.length) continue;
      parts.push(text.slice(cursor, range.start));
      parts.push(
        range.kind === "task" ? (
          <span
            key={range.start}
            data-composer-task={range.taskId}
            data-status-tone={range.muted ? "muted" : undefined}
          >
            {text.slice(range.start, range.end)}
          </span>
        ) : (
          <span
            key={range.start}
            data-composer-mention={range.kind}
            data-mention-accent={range.accent}
          >
            {text.slice(range.start, range.end)}
          </span>
        ),
      );
      cursor = range.end;
    }
    parts.push(text.slice(cursor));
    return cursor ? parts : null;
  }, [agentTokens, groupTokens, pathRoot, taskTokens, text]);

  if (!content) return null;
  return (
    <div
      className={classNames(
        "pointer-events-none absolute inset-0 overflow-hidden border-none text-transparent",
        textLayout,
      )}
      style={{ minHeight, maxHeight, fontSize: `${fontSize}px`, lineHeight: `${lineHeight}px` }}
      aria-hidden="true"
      data-composer-mention-overlay
    >
      <div style={{ transform: `translateY(-${scrollTop}px)` }}>{content}</div>
    </div>
  );
}
