import { buttonVariants } from "./ui/button-variants";
import { GraphicViewer } from "./viewer/GraphicViewer";
import { FloatingPortal } from "@floating-ui/react";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import MarkdownIt from "markdown-it";
import markdownItCjkFriendly from "markdown-it-cjk-friendly";
import { markdownMentions } from "./markdownMentions";
import { markdownPaths } from "./markdownPaths";
import { renderToStaticMarkup } from "react-dom/server";
import { useTranslation } from "react-i18next";
import { CheckIcon, CloseIcon, CopyIcon, ExpandIcon, TerminalIcon } from "./Icons";
import { classNames } from "../utils/classNames";
import { copyTextToClipboard } from "../utils/copy";
import { activateMermaidBlocks, isMermaidFenceLanguage, toggleMermaidView } from "../utils/mermaid";
import { useModalA11y } from "../hooks/useModalA11y";
import { useChatObscuringView } from "../hooks/useChatObscuringView";
import type { MessageMentionToken, MessageTaskToken } from "../utils/mentionHighlight";
import { useScrimEntry } from "./ui/useScrimEntry";
import { bringableCommand } from "../features/groupTerminal/groupTerminalCommand";

const copyIconMarkup = renderToStaticMarkup(
  <CopyIcon className="w-3.5 h-3.5" strokeWidth={2} aria-hidden="true" />,
);
const copiedIconMarkup = renderToStaticMarkup(
  <CheckIcon className="w-3.5 h-3.5" strokeWidth={2} aria-hidden="true" />,
);
const expandIconMarkup = renderToStaticMarkup(
  <ExpandIcon className="w-3.5 h-3.5" strokeWidth={2} aria-hidden="true" />,
);
const terminalIconMarkup = renderToStaticMarkup(
  <TerminalIcon className="w-3.5 h-3.5" strokeWidth={2} aria-hidden="true" />,
);

let sharedMarkdownCache: { key: string; instance: MarkdownIt } | null = null;

type MermaidPreviewState = {
  svg: string;
  source: string;
  naturalWidth: number;
  naturalHeight: number;
};

type MermaidLabels = {
  copy: string;
  copied: string;
  diagram: string;
  expand: string;
  expandDiagram: string;
  previewHint: string;
  viewDiagram: string;
  viewSource: string;
};

function MermaidPreviewDialog({
  preview,
  labels,
  closeLabel,
  onClose,
}: {
  preview: MermaidPreviewState;
  labels: MermaidLabels;
  closeLabel: string;
  onClose: () => void;
}) {
  const [showSource, setShowSource] = useState(false);
  const [copied, setCopied] = useState(false);
  const titleId = useId();
  const { modalRef } = useModalA11y(true, onClose);
  const scrimRef = useScrimEntry<HTMLDivElement>();
  useChatObscuringView(true);

  useEffect(() => {
    if (!copied) return;
    const timer = window.setTimeout(() => setCopied(false), 2000);
    return () => window.clearTimeout(timer);
  }, [copied]);

  const copySource = async () => {
    if (await copyTextToClipboard(preview.source)) setCopied(true);
  };

  return (
    <FloatingPortal>
      <div className="fixed inset-0 z-[90] flex items-center justify-center sm:p-4">
        <div
          ref={scrimRef}
          className="absolute inset-0 glass-overlay"
          onPointerDown={onClose}
          aria-hidden="true"
        />
        <div
          ref={modalRef}
          className="glass-modal relative z-[91] flex h-[100dvh] w-full flex-col overflow-hidden rounded-none border shadow-2xl sm:h-[min(92vh,64rem)] sm:w-[min(96vw,100rem)] sm:rounded-2xl"
          role="dialog"
          aria-modal="true"
          aria-labelledby={titleId}
        >
          <div className="flex flex-shrink-0 items-center justify-between gap-3 border-b border-[var(--glass-border-subtle)] px-3 py-2.5 sm:px-4">
            <div className="min-w-0">
              <p
                id={titleId}
                className="truncate text-sm font-semibold text-[var(--color-text-primary)]"
              >
                {labels.diagram}
              </p>
              <p className="hidden truncate text-xs text-[var(--color-text-tertiary)] sm:block">
                {labels.previewHint}
              </p>
            </div>
            <div className="flex flex-shrink-0 items-center gap-1.5">
              <button
                type="button"
                className={`${buttonVariants({ variant: "secondary", size: "sm" })} max-sm:min-h-11`}
                onClick={() => setShowSource((current) => !current)}
                aria-pressed={showSource}
              >
                {showSource ? labels.viewDiagram : labels.viewSource}
              </button>
              <button
                type="button"
                className={`${buttonVariants({ variant: "secondary", size: "sm" })} max-sm:min-h-11`}
                onClick={() => void copySource()}
                aria-label={copied ? labels.copied : labels.copy}
              >
                {copied ? (
                  <CheckIcon
                    className="h-3.5 w-3.5 text-green-600 dark:text-emerald-400"
                    data-status-tone="ok"
                  />
                ) : (
                  <CopyIcon className="h-3.5 w-3.5" />
                )}
                <span className="hidden sm:inline">{copied ? labels.copied : labels.copy}</span>
              </button>
              <button
                type="button"
                className={`${buttonVariants({ variant: "ghost", size: "icon" })} max-sm:h-11 max-sm:w-11`}
                onClick={onClose}
                aria-label={closeLabel}
                title={closeLabel}
              >
                <CloseIcon className="h-4 w-4" />
              </button>
            </div>
          </div>

          {showSource ? (
            <pre className="mermaid-preview-source">
              <code>{preview.source}</code>
            </pre>
          ) : (
            <GraphicViewer
              svg={preview.svg}
              width={preview.naturalWidth}
              height={preview.naturalHeight}
              alt={labels.diagram}
            />
          )}
        </div>
      </div>
    </FloatingPortal>
  );
}

interface MarkdownRendererProps {
  content: string;
  isDark?: boolean;
  className?: string;
  /** Force light text (for colored backgrounds like user messages) */
  invertText?: boolean;
  /** Render Mermaid fences. Kept opt-in because this renderer is shared by non-message surfaces. */
  enableMermaid?: boolean;
  /** Map document-relative image and link URLs; omitted by ordinary message consumers. */
  resolveUrl?: (url: string, kind: "image" | "link") => string;
  onRendered?: () => void;
  /** References to mark in text, as `getMessageMentionTokens` returns them. */
  mentionTokens?: readonly MessageMentionToken[];
  /** Existing group tasks to mark in message text; omitted on non-message surfaces. */
  taskTokens?: readonly MessageTaskToken[];
  /** Only message text with a validated workspace scope may expose path actions. */
  pathRoot?: string;
  /** Given where a single-line shell command can go to the Group terminal. */
  onBringToTerminal?: (command: string) => void;
}

export function MarkdownRenderer({
  content,
  isDark,
  className,
  invertText,
  enableMermaid = false,
  resolveUrl,
  onRendered,
  mentionTokens,
  taskTokens,
  pathRoot,
  onBringToTerminal,
}: MarkdownRendererProps) {
  const { t } = useTranslation(["chat", "common"]);
  const containerRef = useRef<HTMLDivElement>(null);
  const [mermaidPreview, setMermaidPreview] = useState<MermaidPreviewState | null>(null);
  const labels = {
    copy: t("common:copy"),
    copied: t("common:copied"),
    close: t("common:close"),
    viewSource: t("chat:mermaid.viewSource"),
    viewDiagram: t("chat:mermaid.viewDiagram"),
    diagram: t("chat:mermaid.diagram"),
    expand: t("chat:mermaid.expand"),
    expandDiagram: t("chat:mermaid.expandDiagram"),
    previewHint: t("chat:mermaid.previewHint"),
    rendering: t("chat:mermaid.rendering"),
    renderFailed: t("chat:mermaid.renderFailed"),
    tooLarge: t("chat:mermaid.tooLarge"),
    tableScrollRegion: t("chat:table.scrollRegion"),
    bringToTerminal: t("chat:groupTerminal.bring"),
  };

  const md = useMemo(() => {
    const sharedKey = resolveUrl
      ? ""
      : [
          enableMermaid ? "1" : "0",
          labels.bringToTerminal,
          labels.copy,
          labels.copied,
          labels.expand,
          labels.expandDiagram,
          labels.renderFailed,
          labels.rendering,
          labels.tableScrollRegion,
          labels.tooLarge,
          labels.viewDiagram,
          labels.viewSource,
        ].join("\u0000");
    if (sharedKey && sharedMarkdownCache?.key === sharedKey) {
      return sharedMarkdownCache.instance;
    }
    const instance = new MarkdownIt({
      html: false, // Security: Disable raw HTML to prevent XSS
      linkify: true,
      breaks: true,
    })
      .use(markdownItCjkFriendly)
      .use(markdownMentions)
      .use(markdownPaths);
    if (resolveUrl) {
      instance.renderer.rules.heading_open = (tokens, index, options, env, renderer) => {
        const title =
          tokens[index + 1]?.children?.map((token) => token.content).join("") || "section";
        const slug =
          title
            .toLowerCase()
            .trim()
            .replace(/[^\p{L}\p{N}_\s-]/gu, "")
            .replace(/\s+/g, "-") || "section";
        const counts: Map<string, number> = (env.workspaceHeadings ??= new Map());
        const count = counts.get(slug) || 0;
        counts.set(slug, count + 1);
        tokens[index].attrSet("id", count ? `${slug}-${count}` : slug);
        return renderer.renderToken(tokens, index, options);
      };
      for (const [rule, attribute, kind] of [
        ["image", "src", "image"],
        ["link_open", "href", "link"],
      ] as const) {
        const original = instance.renderer.rules[rule];
        instance.renderer.rules[rule] = (tokens, index, options, env, renderer) => {
          const token = tokens[index];
          const resolved = resolveUrl(token.attrGet(attribute) || "", kind);
          token.attrSet(attribute, instance.validateLink(resolved) ? resolved : "");
          return original
            ? original(tokens, index, options, env, renderer)
            : renderer.renderToken(tokens, index, options);
        };
      }
    } else {
      // A web address (http:, https: or //) opens in a new tab rather than replacing
      // CCCC, even one on CCCC's own origin. Relative paths, anchors and other schemes
      // such as mailto: keep the browser's own handling.
      instance.renderer.rules.link_open = (tokens, index, options, _env, renderer) => {
        const token = tokens[index];
        if (/^(?:https?:)?\/\//i.test(token.attrGet("href") || "")) {
          token.attrSet("target", "_blank");
          token.attrSet("rel", "noopener noreferrer");
        }
        return renderer.renderToken(tokens, index, options);
      };
    }
    const escapedTableScrollRegion = instance.utils.escapeHtml(labels.tableScrollRegion);
    instance.renderer.rules.table_open = (tokens, idx, options, _env, self) =>
      `<div class="markdown-table-scroll" role="region" tabindex="0" aria-label="${escapedTableScrollRegion}">${self.renderToken(tokens, idx, options)}`;
    instance.renderer.rules.table_close = (tokens, idx, options, _env, self) =>
      `${self.renderToken(tokens, idx, options)}</div>`;
    instance.renderer.rules.fence = (tokens, idx, _options, env) => {
      const token = tokens[idx];
      const info = String(token.info || "").trim();
      const rawLang = info.split(/\s+/)[0] || "";
      const finalLang = rawLang.toLowerCase().trim() || "text";
      const escapedLang = instance.utils.escapeHtml(finalLang);
      const escaped = instance.utils.escapeHtml(token.content || "");
      const encodedCode = encodeURIComponent(token.content || "");
      const escapedCopy = instance.utils.escapeHtml(labels.copy);
      const escapedCopied = instance.utils.escapeHtml(labels.copied);
      // Asked per render, so one shared instance serves messages with and without it.
      const command = env?.bringToTerminal ? bringableCommand(rawLang, token.content || "") : null;
      const terminalButton =
        command === null
          ? ""
          : '<button type="button" class="copy-button flex items-center gap-1 select-none" data-cccc-markdown-terminal data-code="' +
            encodeURIComponent(command) +
            '">' +
            '<span class="pointer-events-none">' +
            terminalIconMarkup +
            "</span>" +
            '<span class="pointer-events-none">' +
            instance.utils.escapeHtml(labels.bringToTerminal) +
            "</span>" +
            "</button>";

      const copyButton =
        '<button type="button" class="copy-button flex items-center gap-1 select-none" data-cccc-markdown-copy data-code="' +
        encodedCode +
        '" aria-label="' +
        escapedCopy +
        '">' +
        '<span class="copy-icon pointer-events-none">' +
        copyIconMarkup +
        "</span>" +
        '<span class="copy-text pointer-events-none">' +
        escapedCopy +
        "</span>" +
        '<span class="copied-icon pointer-events-none hidden text-green-500 dark:text-emerald-400">' +
        copiedIconMarkup +
        "</span>" +
        '<span class="copied-text pointer-events-none hidden text-green-500 dark:text-emerald-400">' +
        escapedCopied +
        "</span>" +
        "</button>";

      if (enableMermaid && isMermaidFenceLanguage(finalLang)) {
        const escapedViewSource = instance.utils.escapeHtml(labels.viewSource);
        const escapedViewDiagram = instance.utils.escapeHtml(labels.viewDiagram);
        const escapedExpand = instance.utils.escapeHtml(labels.expand);
        const escapedExpandDiagram = instance.utils.escapeHtml(labels.expandDiagram);
        const escapedRendering = instance.utils.escapeHtml(labels.rendering);
        const escapedRenderFailed = instance.utils.escapeHtml(labels.renderFailed);
        const escapedTooLarge = instance.utils.escapeHtml(labels.tooLarge);

        return (
          '<div class="code-block-wrapper mermaid-block-wrapper" data-mermaid-block data-mermaid-state="pending">' +
          '<div class="code-block-header">' +
          '<span class="code-block-lang">MERMAID</span>' +
          '<span class="mermaid-block-actions">' +
          '<button type="button" class="mermaid-expand-button" data-cccc-mermaid-expand aria-label="' +
          escapedExpandDiagram +
          '" title="' +
          escapedExpandDiagram +
          '" hidden>' +
          '<span class="pointer-events-none">' +
          expandIconMarkup +
          '</span><span class="pointer-events-none hidden sm:inline">' +
          escapedExpand +
          "</span></button>" +
          '<button type="button" class="mermaid-view-toggle" data-cccc-mermaid-toggle aria-pressed="false" data-view-source-label="' +
          escapedViewSource +
          '" data-view-diagram-label="' +
          escapedViewDiagram +
          '">' +
          escapedViewSource +
          "</button>" +
          copyButton +
          "</span>" +
          "</div>" +
          '<div class="mermaid-status" data-cccc-mermaid-status role="status">' +
          escapedRendering +
          "</div>" +
          '<div class="mermaid-render-target" data-cccc-mermaid-target data-press-static role="button" tabindex="0" aria-label="' +
          escapedExpandDiagram +
          '" title="' +
          escapedExpandDiagram +
          '"></div>' +
          '<div class="mermaid-error" data-cccc-mermaid-error role="alert" hidden data-render-failed="' +
          escapedRenderFailed +
          '" data-too-large="' +
          escapedTooLarge +
          '"></div>' +
          '<pre class="mermaid-source" data-cccc-mermaid-source hidden><code class="language-mermaid">' +
          escaped +
          "</code></pre>" +
          "</div>"
        );
      }

      // Render the full fence here so markdown-it does not wrap custom markup in another pre/code pair.
      return (
        '<div class="code-block-wrapper relative group">' +
        '<div class="code-block-header flex items-center justify-between">' +
        '<span class="code-block-lang uppercase">' +
        escapedLang +
        "</span>" +
        terminalButton +
        copyButton +
        "</div>" +
        '<pre><code class="language-' +
        escapedLang +
        '">' +
        escaped +
        "</code></pre>" +
        "</div>"
      );
    };
    if (sharedKey) {
      sharedMarkdownCache = { key: sharedKey, instance };
    }
    return instance;
  }, [
    enableMermaid,
    resolveUrl,
    labels.bringToTerminal,
    labels.copy,
    labels.copied,
    labels.expand,
    labels.expandDiagram,
    labels.renderFailed,
    labels.rendering,
    labels.tableScrollRegion,
    labels.tooLarge,
    labels.viewDiagram,
    labels.viewSource,
  ]);

  const offersBring = Boolean(onBringToTerminal);
  const htmlContent = useMemo(() => {
    return md.render(content || "", {
      bringToTerminal: offersBring,
      mentionTokens,
      pathRoot,
      taskTokens,
    });
  }, [md, offersBring, content, mentionTokens, pathRoot, taskTokens]);
  // Mermaid renders into this subtree imperatively. Keep the prop object stable so unrelated parent
  // renders do not make React replace the subtree and reset completed diagrams back to "pending".
  const renderedHtml = useMemo(() => ({ __html: htmlContent }), [htmlContent]);

  useEffect(() => {
    onRendered?.();
  }, [htmlContent, onRendered]);

  const openMermaidPreview = useCallback((trigger: HTMLElement) => {
    const block = trigger.closest<HTMLElement>("[data-mermaid-block]");
    if (!block || block.dataset.mermaidState !== "rendered") return;
    const target = block.querySelector<HTMLElement>("[data-cccc-mermaid-target]");
    const svg = target?.querySelector<SVGSVGElement>("svg");
    const copyButton = block.querySelector<HTMLButtonElement>("button[data-cccc-markdown-copy]");
    if (!target || !svg || !copyButton) return;

    let source = "";
    try {
      source = decodeURIComponent(copyButton.dataset.code || "");
    } catch {
      return;
    }
    const naturalWidth = Number(
      svg.viewBox?.baseVal?.width || svg.getBoundingClientRect().width || 1,
    );
    const naturalHeight = Number(
      svg.viewBox?.baseVal?.height || svg.getBoundingClientRect().height || 1,
    );
    setMermaidPreview({
      svg: target.innerHTML,
      source,
      naturalWidth: Number.isFinite(naturalWidth) && naturalWidth > 0 ? naturalWidth : 1,
      naturalHeight: Number.isFinite(naturalHeight) && naturalHeight > 0 ? naturalHeight : 1,
    });
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (!container || !enableMermaid) return;
    return activateMermaidBlocks(container, {
      theme: isDark || invertText ? "dark" : "default",
      renderFailedLabel: labels.renderFailed,
      tooLargeLabel: labels.tooLarge,
    });
  }, [enableMermaid, htmlContent, invertText, isDark, labels.renderFailed, labels.tooLarge]);

  // Use event delegation because the Markdown tree is produced as HTML.
  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    const handleClick = async (e: MouseEvent) => {
      const expand = (e.target as HTMLElement).closest<HTMLButtonElement>(
        "button[data-cccc-mermaid-expand]",
      );
      if (expand) {
        e.preventDefault();
        e.stopPropagation();
        openMermaidPreview(expand);
        return;
      }

      const toggle = (e.target as HTMLElement).closest<HTMLButtonElement>(
        "button[data-cccc-mermaid-toggle]",
      );
      if (toggle) {
        e.preventDefault();
        e.stopPropagation();
        toggleMermaidView(toggle);
        return;
      }

      const target = (e.target as HTMLElement).closest<HTMLElement>("[data-cccc-mermaid-target]");
      if (target) {
        e.preventDefault();
        e.stopPropagation();
        openMermaidPreview(target);
        return;
      }

      const bring = (e.target as HTMLElement).closest<HTMLButtonElement>(
        "button[data-cccc-markdown-terminal]",
      );
      if (bring) {
        e.preventDefault();
        e.stopPropagation();
        const command = decodeURIComponent(bring.dataset.code || "");
        if (command) onBringToTerminal?.(command);
        return;
      }

      const button = (e.target as HTMLElement).closest<HTMLButtonElement>(
        "button[data-cccc-markdown-copy]",
      );
      if (!button) return;

      e.preventDefault();
      e.stopPropagation();

      const code = decodeURIComponent(button.getAttribute("data-code") || "");
      if (!code) {
        console.error("No code found in data-code attribute");
        return;
      }
      try {
        const copied = await copyTextToClipboard(code);
        if (!copied) throw new Error("copy failed");
        // Toggle state through CSS classes to avoid React DOM sync issues from innerHTML edits.
        button.classList.add("copied", "pointer-events-none");
        const copyIcon = button.querySelector(".copy-icon");
        const copyText = button.querySelector(".copy-text");
        const copiedIcon = button.querySelector(".copied-icon");
        const copiedText = button.querySelector(".copied-text");
        if (copyIcon) copyIcon.classList.add("hidden");
        if (copyText) copyText.classList.add("hidden");
        if (copiedIcon) copiedIcon.classList.remove("hidden");
        if (copiedText) copiedText.classList.remove("hidden");

        setTimeout(() => {
          button.classList.remove("copied", "pointer-events-none");
          if (copyIcon) copyIcon.classList.remove("hidden");
          if (copyText) copyText.classList.remove("hidden");
          if (copiedIcon) copiedIcon.classList.add("hidden");
          if (copiedText) copiedText.classList.add("hidden");
        }, 2000);
      } catch (err) {
        console.error("Failed to copy code:", err);
      }
    };

    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key !== "Enter" && e.key !== " ") return;
      const target = (e.target as HTMLElement).closest<HTMLElement>("[data-cccc-mermaid-target]");
      if (!target) return;
      e.preventDefault();
      e.stopPropagation();
      openMermaidPreview(target);
    };

    container.addEventListener("click", handleClick);
    container.addEventListener("keydown", handleKeyDown);
    return () => {
      container.removeEventListener("click", handleClick);
      container.removeEventListener("keydown", handleKeyDown);
    };
  }, [htmlContent, onBringToTerminal, openMermaidPreview]);

  return (
    <>
      <div
        ref={containerRef}
        className={classNames(
          "markdown-body prose max-w-none prose-sm",
          isDark || invertText ? "prose-invert" : "",
          "[&_p]:m-0 [&_ul]:my-1 [&_ol]:my-1",
          "[&_a]:![color:inherit] [&_a]:underline",
          className,
        )}
        style={{ color: "inherit" }}
        dangerouslySetInnerHTML={renderedHtml}
      />
      {mermaidPreview && (
        <MermaidPreviewDialog
          preview={mermaidPreview}
          labels={labels}
          closeLabel={labels.close}
          onClose={() => setMermaidPreview(null)}
        />
      )}
    </>
  );
}
