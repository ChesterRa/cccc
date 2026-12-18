import { Fragment, useEffect, useRef } from "react";
import { useComposerMenuHeight } from "./useComposerMenuHeight";
import { useTranslation } from "react-i18next";

import { classNames } from "../../utils/classNames";
import { MENTION_SELECTORS, type ComposerMentionSuggestion } from "./chatMentionSuggestions";

type ChatMentionMenuProps = {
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
        // The row's mark is already "@", so a selector shows "@ all", like "@ Builder".
        const label =
          item.kind === "agent" && MENTION_SELECTORS.includes(item.value)
            ? item.value.slice(1)
            : item.label;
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
              // LCD menus own the state colours: hover, focus and the selected option are
              // set in reverse (lcd.css), and the list's own mark stays hidden.
              className="relative w-full text-left px-4 py-3 text-sm outline-none"
              role="option"
              aria-selected={selected}
              onMouseDown={(event) => {
                event.preventDefault();
                onSelect(item);
              }}
              onMouseEnter={() => onHover(index)}
            >
              <div className="flex items-center gap-2 min-w-0">
                <span className="opacity-70 flex-shrink-0 font-semibold">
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
                      {label}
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
                        className="shrink-0 rounded-full border px-1.5 py-0.5 text-xs font-semibold leading-none"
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
                    <div className="line-clamp-2 break-words text-xs leading-4" data-lcd-hint>
                      {item.description}
                    </div>
                  ) : null}
                  {item.meta ? (
                    <div className="truncate text-xs leading-4" data-lcd-hint>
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
