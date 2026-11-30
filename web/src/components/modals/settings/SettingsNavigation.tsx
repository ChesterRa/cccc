import { useTranslation } from "react-i18next";
import { UnderlineTabs } from "../../ui/underline-tabs";
import type { SettingsScope } from "./types";
import { ScopeTooltip } from "./ScopeTooltip";

interface SettingsTabOption {
  id: string;
  label: string;
}

interface SettingsNavigationProps {
  groupId?: string;
  groupTitle?: string;
  scope: SettingsScope;
  scopeRootUrl: string;
  globalEnabled: boolean;
  tabs: SettingsTabOption[];
  activeTab: string;
  onScopeChange: (scope: SettingsScope) => void;
  onTabChange: (tabId: string) => void;
}

export function SettingsNavigation({
  groupId,
  groupTitle,
  scope,
  scopeRootUrl,
  globalEnabled,
  tabs,
  activeTab,
  onScopeChange,
  onTabChange,
}: SettingsNavigationProps) {
  const { t } = useTranslation("settings");
  const globalScopeTitle = globalEnabled
    ? t("navigation.globalScopeTitle")
    : t("navigation.globalLockedTitle");
  const globalScopeContent = globalEnabled
    ? t("navigation.globalScopeContent")
    : t("navigation.globalLockedContent");
  const groupTarget = scopeRootUrl || groupId;
  // One explanation of both scopes beside the switch, not on its keys: a disabled
  // key cannot carry why the instance is locked.
  const scopeHelp = (
    <ScopeTooltip
      title={t("navigation.targetScope")}
      content={
        <>
          <p>
            <strong>{t("navigation.groupScopeTitle")}</strong>{" "}
            {groupTarget
              ? t("navigation.groupScopeContent", { scopeRoot: groupTarget })
              : t("navigation.groupScopeNoGroup")}
          </p>
          <p className="mt-1.5">
            <strong>{globalScopeTitle}</strong> {globalScopeContent}
          </p>
        </>
      }
    />
  );
  const tabButtonClass = (active: boolean) =>
    `w-full flex h-9 items-center rounded-lg px-3 text-sm transition-[background-color,color,box-shadow] ${
      active
        ? "bg-[var(--color-bg-primary)] font-semibold text-[var(--color-text-primary)] shadow-[0_0_0_1px_var(--glass-border-subtle)]"
        : "text-[var(--color-text-secondary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
    }`;
  const mobileScopeButtonClass = (active: boolean) =>
    `min-w-0 flex-1 flex items-center justify-center px-3 py-2 rounded-xl text-sm min-h-[44px] font-medium transition-[background-color,border-color,color,box-shadow] ${
      active
        ? "border border-[var(--glass-border-subtle)] bg-[var(--glass-tab-bg-active)] text-[var(--color-text-primary)] shadow-sm"
        : "border border-transparent bg-transparent text-[var(--color-text-tertiary)] hover:bg-[var(--glass-tab-bg-hover)] hover:text-[var(--color-text-primary)]"
    }`;

  return (
    <>
      <aside
        className="hidden min-h-0 w-64 shrink-0 flex-col border-r border-[var(--glass-border-subtle)] bg-[var(--color-bg-secondary)] sm:flex"
        data-settings-nav
      >
        <div className="flex items-center gap-1 px-3 pt-4 pb-2">
          <div
            role="group"
            aria-label={t("navigation.targetScope")}
            className="grid min-w-0 flex-1 grid-cols-2 rounded-[10px] bg-[var(--glass-tab-bg)] p-[3px]"
            data-settings-scope-switch
          >
            {(
              [
                ["group", t("navigation.thisGroup"), !groupId],
                ["global", t("navigation.global"), !globalEnabled],
              ] as const
            ).map(([value, label, disabled]) => (
              <button
                key={value}
                type="button"
                aria-pressed={scope === value}
                disabled={disabled}
                onClick={() => onScopeChange(value)}
                className={`h-8 min-w-0 truncate rounded-lg px-2 text-[13px] transition-colors focus-visible:outline-2 disabled:opacity-40 ${
                  scope === value
                    ? "bg-[var(--color-bg-primary)] font-semibold text-[var(--color-text-primary)] shadow-[0_1px_2px_rgba(24,24,27,0.08)]"
                    : "text-[var(--color-text-tertiary)] hover:text-[var(--color-text-primary)]"
                }`}
              >
                <span className="inline-block max-w-full truncate">{label}</span>
              </button>
            ))}
          </div>
          {/* The desktop sidebar stays bare in the usual case; only a locked instance
              key needs the help beside it, since a disabled key cannot say why. */}
          {!globalEnabled && scopeHelp}
        </div>

        <nav className="flex-1 overflow-y-auto scrollbar-hide px-3 pb-4 pt-2">
          <div className="space-y-1">
            {tabs.map((tab) => (
              <button
                key={tab.id}
                onClick={() => onTabChange(tab.id)}
                aria-current={activeTab === tab.id ? "page" : undefined}
                className={tabButtonClass(activeTab === tab.id)}
              >
                {typeof tab.label === "string" ? <span>{tab.label}</span> : tab.label}
              </button>
            ))}
          </div>
        </nav>
      </aside>

      <div className="sm:hidden flex flex-col flex-shrink-0">
        <div
          className="px-4 py-3 border-b border-[var(--glass-border-subtle)]"
          data-settings-scope-row
        >
          <div className="flex items-center gap-2">
            <div
              role="group"
              aria-label={t("navigation.targetScope")}
              className="flex min-w-0 flex-1 items-stretch gap-2"
              data-settings-scope-switch
            >
              <button
                type="button"
                onClick={() => onScopeChange("group")}
                aria-pressed={scope === "group"}
                disabled={!groupId}
                className={`${mobileScopeButtonClass(scope === "group")} disabled:opacity-40`}
              >
                <span className="min-w-0 truncate">
                  {t("navigation.thisGroup")}
                  {groupTitle ? (
                    <span className="font-normal text-[var(--color-text-secondary)]">
                      {" "}
                      · {groupTitle}
                    </span>
                  ) : null}
                </span>
              </button>

              <button
                type="button"
                onClick={() => onScopeChange("global")}
                aria-pressed={scope === "global"}
                disabled={!globalEnabled}
                className={`${mobileScopeButtonClass(scope === "global")} disabled:opacity-40`}
              >
                <span className="min-w-0">{t("navigation.global")}</span>
              </button>
            </div>
            {scopeHelp}
          </div>
        </div>

        <UnderlineTabs
          className="flex-shrink-0 px-4"
          activation="manual"
          ariaLabel={t("title")}
          idBase="settings-mobile"
          tabs={tabs.map((tab) => ({
            id: tab.id,
            label: tab.label,
            panelId: "settings-mobile-panel",
          }))}
          activeId={activeTab}
          onChange={onTabChange}
        />
      </div>
    </>
  );
}
