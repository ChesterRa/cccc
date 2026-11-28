import type MarkdownIt from "markdown-it";
import type { Token } from "markdown-it";
import {
  findMessageLinkRanges,
  findMessageMentionRanges,
  findMessageTaskRanges,
  type MessageMentionToken,
  type MessageTaskToken,
} from "../utils/mentionHighlight";
import { findMessagePathRanges } from "../utils/messagePaths";

/**
 * Wraps the references listed in `env.mentionTokens` in `<span data-message-mention>`, with the
 * agent's accent slot in `data-mention-accent`.
 * Only plain text is marked: link text, inline code and code blocks keep their own formatting.
 */
export function markdownMentions(md: MarkdownIt) {
  // Linkify treats CJK punctuation and the prose after it as part of the URL.
  // Only adjust automatically detected links; explicit Markdown links keep their target.
  md.core.ruler.push("message_link_boundaries", (state) => {
    for (const block of state.tokens) {
      if (block.type !== "inline" || !block.children) continue;
      const children = block.children;
      for (let index = 0; index + 2 < children.length; index += 1) {
        const open = children[index];
        const text = children[index + 1];
        const close = children[index + 2];
        if (
          open.type !== "link_open" ||
          open.markup !== "linkify" ||
          text.type !== "text" ||
          close.type !== "link_close"
        )
          continue;
        // Fuzzy domains turn common file names such as AGENTS.md into external links.
        // Keep explicit protocols, www links and email addresses.
        if (
          !/^(?:[A-Za-z][A-Za-z\d+.-]*:\/\/|www\.)/iu.test(text.content) &&
          !/^mailto:/iu.test(open.attrGet("href") || "")
        ) {
          children.splice(index, 3, text);
          continue;
        }
        const ranges = findMessageLinkRanges(text.content);
        if (
          !ranges.length ||
          ranges[0].start !== 0 ||
          (ranges.length === 1 && ranges[0].end === text.content.length)
        )
          continue;
        const parts: Token[] = [];
        const addText = (value: string) => {
          if (!value) return;
          const token = new state.Token("text", "", 0);
          token.content = value;
          parts.push(token);
        };
        let cursor = 0;
        for (const range of ranges) {
          addText(text.content.slice(cursor, range.start));
          const link = new state.Token("link_open", "a", 1);
          link.markup = "linkify";
          link.info = "auto";
          link.attrSet("href", md.normalizeLink(range.href));
          parts.push(link);
          addText(text.content.slice(range.start, range.end));
          parts.push(new state.Token("link_close", "a", -1));
          cursor = range.end;
        }
        addText(text.content.slice(cursor));
        children.splice(index, 3, ...parts);
        index += parts.length - 1;
      }
    }
  });
  md.core.ruler.push("message_mentions", (state) => {
    const known: readonly MessageMentionToken[] | undefined = state.env?.mentionTokens;
    if (!known?.length) return;
    const textToken = (content: string) => {
      const token = new state.Token("text", "", 0);
      token.content = content;
      return token;
    };
    for (const block of state.tokens) {
      if (block.type !== "inline" || !block.children) continue;
      let linkDepth = 0;
      block.children = block.children.flatMap((child): Token[] => {
        if (child.type === "link_open") linkDepth += 1;
        if (child.type === "link_close") linkDepth -= 1;
        if (child.type !== "text" || linkDepth > 0) return [child];
        const paths = findMessagePathRanges(child.content, state.env?.pathRoot || "");
        const ranges = findMessageMentionRanges(child.content, known).filter(
          (mention) => !paths.some((path) => mention.start < path.end && path.start < mention.end),
        );
        if (!ranges.length) return [child];
        const tokens: Token[] = [];
        let cursor = 0;
        for (const range of ranges) {
          if (range.start > cursor)
            tokens.push(textToken(child.content.slice(cursor, range.start)));
          const open = new state.Token("message_mention_open", "span", 1);
          open.attrSet("data-message-mention", range.kind);
          if (range.accent !== undefined) open.attrSet("data-mention-accent", String(range.accent));
          tokens.push(
            open,
            textToken(child.content.slice(range.start, range.end)),
            new state.Token("message_mention_close", "span", -1),
          );
          cursor = range.end;
        }
        if (cursor < child.content.length) tokens.push(textToken(child.content.slice(cursor)));
        return tokens;
      });
    }
  });
  md.core.ruler.push("message_tasks", (state) => {
    const known: readonly MessageTaskToken[] | undefined = state.env?.taskTokens;
    if (!known?.length) return;
    const textToken = (content: string) => {
      const token = new state.Token("text", "", 0);
      token.content = content;
      return token;
    };
    const isUnderscoreEmOpen = (token: Token | undefined) =>
      Boolean(
        token &&
        (token.type === "em_open" || token.type === "strong_open") &&
        token.markup.startsWith("_"),
      );
    const isUnderscoreEmClose = (token: Token | undefined) =>
      Boolean(
        token &&
        (token.type === "em_close" || token.type === "strong_close") &&
        token.markup.startsWith("_"),
      );
    for (const block of state.tokens) {
      if (block.type !== "inline" || !block.children) continue;
      let linkDepth = 0;
      let mentionDepth = 0;
      const children = block.children;
      block.children = children.flatMap((child, index): Token[] => {
        if (child.type === "link_open") linkDepth += 1;
        if (child.type === "link_close") linkDepth -= 1;
        if (child.type === "message_mention_open") mentionDepth += 1;
        if (child.type === "message_mention_close") mentionDepth -= 1;
        if (child.type !== "text" || linkDepth > 0 || mentionDepth > 0) return [child];
        const paths = findMessagePathRanges(child.content, state.env?.pathRoot || "");
        const prev = children[index - 1];
        const next = children[index + 1];
        const ranges = findMessageTaskRanges(child.content, known).filter((task) => {
          if (paths.some((path) => task.start < path.end && path.start < task.end)) return false;
          // In raw text `_T42_` has an underscore adjacent to the word, so daemon does not match it.
          if (task.start === 0 && isUnderscoreEmOpen(prev)) return false;
          if (task.end === child.content.length && isUnderscoreEmClose(next)) return false;
          return true;
        });
        if (!ranges.length) return [child];
        const tokens: Token[] = [];
        let cursor = 0;
        for (const range of ranges) {
          if (range.start > cursor)
            tokens.push(textToken(child.content.slice(cursor, range.start)));
          const open = new state.Token("message_task_open", "span", 1);
          open.attrSet("role", "button");
          open.attrSet("tabindex", "0");
          open.attrSet("data-message-task", range.taskId);
          if (range.muted) open.attrSet("data-status-tone", "muted");
          tokens.push(
            open,
            textToken(child.content.slice(range.start, range.end)),
            new state.Token("message_task_close", "span", -1),
          );
          cursor = range.end;
        }
        if (cursor < child.content.length) tokens.push(textToken(child.content.slice(cursor)));
        return tokens;
      });
    }
  });
}
