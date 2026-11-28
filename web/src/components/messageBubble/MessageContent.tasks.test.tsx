// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { MarkdownRenderer } from "../MarkdownRenderer";
import { MessageContent } from "./MessageContent";
import { MessageMentionText } from "./MessageMentionText";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

describe("inline task highlighting across plain text and Markdown paths", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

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

  it("highlights known tasks in plain text while skipping links, paths, mentions, and non-existent IDs", () => {
    const markup = renderToStaticMarkup(
      <MessageMentionText
        text="看下T042的进度，还有（t041）、T999、docs/T042/a.md 和 https://example.test/T042"
        mentionTokens={[]}
        taskTokens={[
          { id: "T042", muted: false },
          { id: "T041", muted: true },
        ]}
        pathRoot="/repo"
      />,
    );
    expect(markup).toContain(
      '看下<span role="button" tabindex="0" data-message-task="T042">T042</span>的进度',
    );
    expect(markup).toContain(
      '（<span role="button" tabindex="0" data-message-task="T041" data-status-tone="muted">t041</span>）',
    );
    expect(markup).toContain('data-message-path="docs/T042/a.md"');
    expect(markup).toContain('href="https://example.test/T042"');
    expect(markup).not.toContain('data-message-task="T999"');
    expect(markup.match(/data-message-task="T042"/g)).toHaveLength(1);
  });

  it("highlights tasks in MarkdownRenderer only when taskTokens are passed and skips code/links/paths/_T042_", () => {
    const mdContent = [
      "请看 **T042**、`T042`、_T042_、[T042](https://example.test/T042)、docs/T042/a.md、T041を確認",
      "",
      "```",
      "T042 inside fence",
      "```",
    ].join("\n");

    const withTokens = renderToStaticMarkup(
      <MarkdownRenderer
        content={mdContent}
        pathRoot="/repo"
        taskTokens={[
          { id: "T042", muted: false },
          { id: "T041", muted: true },
        ]}
      />,
    );
    // Only **T042** highlights; inline code, _T042_, link, path, and fenced code do not.
    expect(withTokens.match(/data-message-task="T042"/g)).toHaveLength(1);
    expect(withTokens).toContain("<code>T042</code>");
    expect(withTokens).toContain("<em>T042</em>");
    expect(withTokens).toContain('data-message-task="T041" data-status-tone="muted"');

    // Non-message MarkdownRenderer callers pass no taskTokens -> zero task spans.
    const withoutTokens = renderToStaticMarkup(<MarkdownRenderer content={mdContent} />);
    expect(withoutTokens).not.toContain("data-message-task");
  });

  it("delegates click, keyboard Enter/Space, and lazy hover native title without baking title into HTML", async () => {
    const onOpenTask = vi.fn();
    let liveTitle = "T042 · Initial title · Active";
    const getTaskTooltip = vi.fn(() => liveTitle);

    await act(async () =>
      root.render(
        <MessageContent
          fallbackText="Check T042 now"
          shouldRenderMarkdown={false}
          isDark={false}
          mentionTokens={[]}
          taskTokens={[{ id: "T042", muted: false }]}
          onOpenTask={onOpenTask}
          getTaskTooltip={getTaskTooltip}
        />,
      ),
    );

    const span = host.querySelector<HTMLElement>('[data-message-task="T042"]')!;
    expect(span).toBeTruthy();
    // Title is not baked into HTML before hover.
    expect(span.getAttribute("title")).toBeNull();

    // Mouse over lazily resolves current title.
    await act(async () => {
      span.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    });
    expect(span.title).toBe("T042 · Initial title · Active");

    // Title updates on next hover without re-rendering MessageContent.
    liveTitle = "T042 · Renamed · Done";
    await act(async () => {
      span.dispatchEvent(new MouseEvent("mouseover", { bubbles: true }));
    });
    expect(span.title).toBe("T042 · Renamed · Done");

    // Click and Enter both activate onOpenTask("T042").
    await act(async () => {
      span.click();
    });
    await act(async () => {
      span.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
    });
    expect(onOpenTask).toHaveBeenCalledTimes(2);
    expect(onOpenTask).toHaveBeenNthCalledWith(1, "T042");
    expect(onOpenTask).toHaveBeenNthCalledWith(2, "T042");
  });
});
