import { Fragment, useEffect, useRef } from "react";
import { useComposerMenuHeight } from "./useComposerMenuHeight";
import { useTranslation } from "react-i18next";

import { classNames } from "../../utils/classNames";
import type { ComposerMentionSuggestion } from "./chatMentionSuggestions";

type ChatMentionMenuProps = {
  isDark: boolean;
  isSmallScreen: boolean;
  items: ComposerMentionSuggestion[];
  status?: "loading" | "incomplete";
  left: number;
  selectedIndex: number;
  onSelect: (item: ComposerMentionSuggestion) => void;
  onHover: (index: number) => void;
};

function taskStatusLabelKey(status: string | undefined) {
  switch (status) {
    case "active":
      return "taskRefStateActive";
    case "planned":
      return "taskRefStatePlanned";
    case "done":
      return "taskRefStateDone";
  }
}

export function ChatMentionMenu({
  isDark,
  isSmallScreen,
  items,
  status,
  left,
  selectedIndex,
  onSelect,
  onHover,
}: ChatMentionMenuProps) {
  const { t } = useTranslation("chat");
  const menuRef = useRef<HTMLDivElement>(null);
  useComposerMenuHeight(menuRef);
  const optionRefs = useRef<Array<HTMLButtonElement | null>>([]);
  const hasTasks = items.some((item) => item.kind === "task");

  useEffect(() => {
    optionRefs.current.length = items.length;
    const node = optionRefs.current[selectedIndex];
    node?.scrollIntoView({ block: "nearest" });
  }, [items, selectedIndex]);

  return (
    <div
      ref={menuRef}
      className={classNames(
        "glass-panel absolute bottom-full left-2 right-2 sm:left-auto sm:right-auto mb-3 w-auto sm:w-80 max-w-[calc(100vw-1rem)] max-h-60 overflow-auto scrollbar-subtle rounded-2xl border shadow-2xl z-30 animate-in fade-in zoom-in-95 duration-200",
      )}
      style={isSmallScreen ? undefined : { left: `${left}px` }}
      role="listbox"
      data-lcd-menu
    >
      {status ? (
        <div role="status" className="px-4 py-2 text-xs text-[var(--color-text-secondary)]">
          {t(status === "loading" ? "connectMentionLoading" : "connectMentionIncomplete")}
        </div>
      ) : null}
      {items.map((item, index) => {
        const selected = index === selectedIndex;
        const startsSection = hasTasks && item.kind !== items[index - 1]?.kind;
        const isTask = item.kind === "task";
        const taskStatus = isTask ? taskStatusLabelKey(item.taskStatus) : undefined;
        return (
          <Fragment key={JSON.stringify([item.kind, item.remote?.instance_id, item.value])}>
            {startsSection ? (
              <div
                aria-hidden="true"
                className="px-4 py-1.5 text-xs font-semibold text-[var(--color-text-secondary)]"
              >
                {t(isTask ? "taskMentionTasks" : "taskMentionGroups")}
              </div>
            ) : null}
            <button
              ref={(node) => {
                optionRefs.current[index] = node;
              }}
              className={classNames(
                "relative w-full text-left px-4 py-3 text-sm transition-colors outline-none",
                isDark
                  ? "text-slate-200 border-b border-white/5"
                  : "text-gray-700 border-b border-black/5",
                selected
                  ? isDark
                    ? "bg-white/12 text-white ring-1 ring-inset ring-white/24"
                    : "bg-black/[0.045] text-gray-950 ring-1 ring-inset ring-black/15"
                  : isDark
                    ? "hover:bg-white/5"
                    : "hover:bg-gray-50",
              )}
              role="option"
              aria-selected={selected}
              onMouseDown={(event) => {
                event.preventDefault();
                onSelect(item);
              }}
              onMouseEnter={() => onHover(index)}
            >
              {selected ? (
                <span
                  className={classNames(
                    "absolute bottom-2 left-1 top-2 w-1 rounded-full",
                    isDark ? "bg-white/70" : "bg-gray-700",
                  )}
                  aria-hidden="true"
                  data-option-mark
                />
              ) : null}
              <div className="flex items-center gap-2 min-w-0">
                <span
                  className={classNames(
                    "opacity-70 flex-shrink-0 font-semibold",
                    selected ? (isDark ? "text-white" : "text-gray-900") : "",
                  )}
                >
                  {isTask ? item.value : item.kind === "group" ? "#" : "@"}
                </span>
                <div className="min-w-0 flex-1">
                  <div className="flex min-w-0 items-center gap-2">
                    <div
                      className={classNames(
                        "min-w-0 flex-1 text-sm leading-5",
                        isTask ? "truncate" : "break-words",
                      )}
                    >
                      {item.label}
                    </div>
                    {taskStatus ? (
                      <span
                        className="shrink-0 whitespace-nowrap rounded-md border border-current px-1.5 text-xs font-semibold"
                        data-lcd-tag
                      >
                        {t(taskStatus)}
                      </span>
                    ) : null}
                    {item.badgeKind ? (
                      <span
                        className={classNames(
                          "shrink-0 rounded-full border px-1.5 py-0.5 text-xs font-semibold leading-none",
                          isDark
                            ? "border-sky-300/20 bg-sky-400/10 text-sky-100"
                            : "border-sky-100 bg-sky-50 text-sky-900",
                        )}
                        data-lcd-tag
                      >
                        {item.badgeKind === "remote"
                          ? t("remoteBadge", { defaultValue: "Remote" })
                          : item.badgeKind}
                      </span>
                    ) : null}
                  </div>
                  {item.remote && !item.remote.fresh ? (
                    <div className="text-xs text-[var(--color-text-tertiary)]">
                      {t("connectMentionStale")}
                    </div>
                  ) : null}
                  {item.description ? (
                    <div
                      className={classNames(
                        "line-clamp-2 break-words text-xs leading-4",
                        isDark ? "text-slate-400" : "text-gray-500",
                      )}
                      data-lcd-hint
                    >
                      {item.description}
                    </div>
                  ) : null}
                  {item.meta ? (
                    <div
                      className={classNames(
                        "truncate text-xs leading-4 opacity-55",
                        isDark ? "text-slate-500" : "text-gray-400",
                      )}
                      data-lcd-hint
                    >
                      {item.meta}
                    </div>
                  ) : null}
                </div>
              </div>
            </button>
          </Fragment>
        );
      })}
    </div>
  );
}
