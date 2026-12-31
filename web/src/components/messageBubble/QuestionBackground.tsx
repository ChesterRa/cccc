import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

// Keep short explanations inline. Measure rendered lines rather than characters:
// a narrow phone, code blocks and late Markdown layout all change the height.
export function QuestionBackground({
  prompt,
  pending,
  children,
}: {
  prompt: ReactNode;
  pending: boolean;
  children: ReactNode;
}) {
  const { t } = useTranslation("chat");
  const title = useRef<HTMLDivElement>(null);
  const content = useRef<HTMLDivElement>(null);
  const [long, setLong] = useState(false);
  const [compact, setCompact] = useState(false);
  useLayoutEffect(() => {
    const node = content.current;
    const heading = title.current;
    if (!node || !heading) return;
    const measure = () => {
      // A long question needs to scroll with its text, too.
      setCompact(
        heading.offsetHeight <= Math.round(4 * parseFloat(getComputedStyle(heading).lineHeight)),
      );
      const height = node.offsetHeight;
      // Closing the disclosure hides the content. Keep the control to reopen it.
      if (height) setLong(height > Math.round(6 * parseFloat(getComputedStyle(node).lineHeight)));
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(node);
    observer.observe(heading);
    return () => observer.disconnect();
  }, []);

  return (
    <div className="min-w-0">
      <div
        ref={title}
        className="font-semibold"
        data-follow-question={(pending && long && compact) || undefined}
      >
        {prompt}
      </div>
      <details open className="mt-2 min-w-0">
        <summary
          hidden={!long}
          className="cursor-pointer py-3 text-sm md:py-2 text-[var(--color-text-secondary)] focus-visible:outline-2 focus-visible:outline-[var(--color-border-focus)]"
        >
          {t("pendingReply.background")}
        </summary>
        <div ref={content} className="flow-root">
          {children}
        </div>
      </details>
    </div>
  );
}
