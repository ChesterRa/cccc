import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { UnderlineTabs } from "../../components/ui/underline-tabs";
import { classNames } from "../../utils/classNames";
import { Cable, Globe2 } from "lucide-react";
import { LcdIcon } from "../../components/Icons";
import { DirectConnectionsPanel } from "./DirectConnectionsPanel";
import { AccountGroupConnectionsPanel } from "./AccountGroupConnectionsPanel";

export function GroupConnectionsPanel(props: {
  groupId: string;
  groupTitle?: string;
  invitation?: string;
  fill?: boolean;
  onOpenAccount: () => void;
}) {
  const { t } = useTranslation("layout");
  const modeId = useId();
  const [mode, setMode] = useState<"account" | "direct">("account");
  const active = props.invitation ? "account" : mode;
  return (
    <div className={props.fill ? "flex h-full min-h-0 flex-col gap-3" : "space-y-4"}>
      {!props.invitation && (
        <div className="shrink-0">
          <UnderlineTabs
            ariaLabel={t("groupConnections.title")}
            idBase={modeId}
            // Only the open mode is mounted, so both tabs control the one content area.
            tabs={(["account", "direct"] as const).map((option) => ({
              id: option,
              panelId: `${modeId}-panel`,
              label: (
                <span className="inline-flex items-center gap-2">
                  <LcdIcon
                    icon={option === "account" ? Globe2 : Cable}
                    glyph={option === "account" ? "globe" : "link"}
                    aria-hidden="true"
                    className="h-4 w-4 shrink-0"
                  />
                  {t(option === "account" ? "direct.account" : "direct.title")}
                </span>
              ),
            }))}
            activeId={active}
            onChange={(option) => setMode(option as "account" | "direct")}
          />
          <p className="mt-2 text-sm text-[var(--color-text-secondary)]">
            {t(
              active === "account"
                ? "groupConnections.accountRequirement"
                : "groupConnections.directRequirement",
            )}
          </p>
        </div>
      )}
      <div
        key={active}
        role={props.invitation ? "region" : "tabpanel"}
        id={`${modeId}-panel`}
        aria-labelledby={props.invitation ? undefined : `${modeId}-tab-${active}`}
        aria-label={
          props.invitation ? t(active === "account" ? "direct.account" : "direct.title") : undefined
        }
        className={classNames(
          "motion-safe:animate-fade-in motion-reduce:animate-none",
          props.fill ? "scrollbar-hide min-h-0 flex-1 overflow-y-auto" : "",
        )}
      >
        {active === "direct" ? (
          <DirectConnectionsPanel
            fill={props.fill}
            key={props.groupId}
            groupId={props.groupId}
            groupTitle={props.groupTitle}
          />
        ) : (
          <AccountGroupConnectionsPanel {...props} />
        )}
      </div>
    </div>
  );
}
