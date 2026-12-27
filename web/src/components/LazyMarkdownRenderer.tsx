import { Suspense, type ReactNode } from "react";
import type { MessageMentionToken, MessageTaskToken } from "../utils/mentionHighlight";
import { lazyPart } from "../utils/lazyPart";

function PlainText({ content, className = "" }: { content: string; className?: string }) {
  return <div className={`whitespace-pre-wrap ${className}`}>{content}</div>;
}
const MarkdownRenderer = lazyPart(
  () => import("./MarkdownRenderer").then((module) => ({ default: module.MarkdownRenderer })),
  PlainText,
);

type LazyMarkdownRendererProps = {
  content: string;
  isDark?: boolean;
  className?: string;
  invertText?: boolean;
  enableMermaid?: boolean;
  fallback?: ReactNode;
  resolveUrl?: (url: string, kind: "image" | "link") => string;
  onRendered?: () => void;
  mentionTokens?: readonly MessageMentionToken[];
  taskTokens?: readonly MessageTaskToken[];
  pathRoot?: string;
  onBringToTerminal?: (command: string) => void;
};

export function LazyMarkdownRenderer({
  content,
  isDark,
  className,
  invertText,
  enableMermaid = false,
  fallback = null,
  resolveUrl,
  onRendered,
  mentionTokens,
  taskTokens,
  pathRoot,
  onBringToTerminal,
}: LazyMarkdownRendererProps) {
  return (
    <Suspense fallback={fallback}>
      <MarkdownRenderer
        content={content}
        isDark={isDark}
        className={className}
        invertText={invertText}
        enableMermaid={enableMermaid}
        resolveUrl={resolveUrl}
        onRendered={onRendered}
        mentionTokens={mentionTokens}
        taskTokens={taskTokens}
        pathRoot={pathRoot}
        onBringToTerminal={onBringToTerminal}
      />
    </Suspense>
  );
}
