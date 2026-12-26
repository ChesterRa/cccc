import { useTranslation } from "react-i18next";

import { MessageSquareTextIcon } from "../Icons";
import { LcdSpinner } from "../LcdSpinner";

export function VirtualMessageListEmptyState({
  isLoadingHistory,
  hasMoreHistory,
  isFilteredEmpty,
  emptyMessage,
  runningMembers = 0,
  soleMember = false,
  onUseStarter,
  quickAdd,
  memberNotices,
  onLoadMore,
}: {
  isLoadingHistory: boolean;
  hasMoreHistory: boolean;
  isFilteredEmpty: boolean;
  emptyMessage?: string;
  runningMembers?: number;
  /** The Group has one member, running or not. */
  soleMember?: boolean;
  /** Puts an opening message in the empty composer. Absent where nobody can write. */
  onUseStarter?: (text: string) => void;
  /** Keys that add one more agent, while the Group has a single member. */
  quickAdd?: (fallback: React.ReactNode) => React.ReactNode;
  /** Members that need their terminal before they can read a message. */
  memberNotices?: React.ReactNode;
  onLoadMore?: () => void;
}) {
  const { t } = useTranslation("chat");

  if (isLoadingHistory) {
    return (
      <div className="flex h-full flex-col items-center justify-center pb-20 text-center">
        <div className="glass-panel flex items-center gap-2 rounded-full px-3 py-1.5 text-[var(--color-text-secondary)] shadow-md">
          <LcdSpinner className="h-4 w-4" />
          <span className="text-xs">{t("loadingHistory", { defaultValue: "Loading..." })}</span>
        </div>
      </div>
    );
  }

  const starters =
    runningMembers > 1
      ? [
          [t("starterChallengeTitle"), t("starterChallengeBody"), t("starterChallengeText")],
          [t("starterSplitTitle"), t("starterSplitBody"), t("starterSplitText")],
        ]
      : [[t("starterSoloTitle"), t("starterSoloBody"), t("starterSoloText")]];

  const notices =
    memberNotices && !isFilteredEmpty && !emptyMessage ? (
      <div className="mt-3 w-full max-w-sm space-y-2 empty:hidden">{memberNotices}</div>
    ) : null;

  return (
    <div className="flex min-h-full flex-col items-center justify-center text-center">
      <div className="mb-4 flex h-14 w-14 items-center justify-center rounded-2xl border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] text-[var(--color-text-muted)] [@media(max-height:480px)]:hidden">
        <MessageSquareTextIcon size={28} />
      </div>
      <p className="text-sm font-medium text-balance text-[var(--color-text-secondary)]">
        {emptyMessage ?? t(isFilteredEmpty ? "noResults" : "emptyStateTitle")}
      </p>
      {!isFilteredEmpty && !emptyMessage && onUseStarter ? (
        <>
          <p className="mt-1 text-xs text-[var(--color-text-tertiary)]">
            {t("emptyStateSubtitle")}
          </p>
          {notices}
          <div className="mt-4 w-full max-w-sm space-y-2 text-left text-xs text-[var(--color-text-tertiary)]">
            {starters.map(([title, body, text]) => (
              <button
                key={title}
                type="button"
                data-chat-starter
                className="flex w-full gap-2 border-t border-[var(--glass-border-subtle)] pt-2 text-left hover:text-[var(--color-text-primary)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45"
                onClick={() => onUseStarter(text)}
              >
                <span className="w-28 flex-shrink-0 text-[var(--color-text-secondary)]">
                  {title}
                </span>
                <span className="min-w-0">{body}</span>
              </button>
            ))}
          </div>
        </>
      ) : (
        notices
      )}
      {soleMember && quickAdd && !isFilteredEmpty && !emptyMessage ? (
        <div className="mt-2 w-full max-w-sm border-t border-[var(--glass-border-subtle)] pt-2 text-left text-xs text-[var(--color-text-tertiary)] empty:hidden">
          {quickAdd(onUseStarter ? <p>{t("starterAddSecond")}</p> : null)}
        </div>
      ) : null}
      {hasMoreHistory && onLoadMore ? (
        <button
          type="button"
          className="mt-4 rounded-full border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg)] px-4 py-2 text-xs font-medium text-[var(--color-text-secondary)] transition-colors hover:bg-[var(--glass-tab-bg-hover)] focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-[var(--color-border-focus)]/45"
          onClick={onLoadMore}
        >
          {t("loadOlderResults")}
        </button>
      ) : null}
    </div>
  );
}
