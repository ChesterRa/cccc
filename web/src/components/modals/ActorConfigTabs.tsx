import { type ReactNode, useId } from "react";
import { UnderlineTabs } from "../ui/underline-tabs";

export interface ActorConfigTab {
  id: string;
  label: string;
  panel: ReactNode;
  disabledReason?: string;
  panelId?: string;
}

interface ActorConfigTabsProps {
  ariaLabel: string;
  tabs: readonly ActorConfigTab[];
  activeId: string;
  onChange: (id: string) => void;
  fill?: boolean;
  hideTabs?: boolean;
}

export function ActorConfigTabs({
  ariaLabel,
  tabs,
  activeId,
  onChange,
  fill,
  hideTabs,
}: ActorConfigTabsProps) {
  const baseId = useId();
  const available = tabs.filter((tab) => !tab.disabledReason);
  const activeTab = available.find((tab) => tab.id === activeId) ?? available[0];

  if (!activeTab) return null;

  const renderedPanels = (() => {
    const panels: { id: string; panel: ReactNode; selected: boolean; labelledBy: string }[] = [];
    const seenPanelKeys = new Set<string>();

    for (const tab of tabs) {
      const panelKey = tab.panelId ?? tab.id;
      if (seenPanelKeys.has(panelKey)) continue;
      seenPanelKeys.add(panelKey);

      const matchingTabs = tabs.filter((t) => (t.panelId ?? t.id) === panelKey);
      const isSelected = matchingTabs.some((t) => t.id === activeTab.id);
      const activeMatchingTab = matchingTabs.find((t) => t.id === activeTab.id) ?? matchingTabs[0];

      panels.push({
        id: panelKey,
        panel: activeMatchingTab.panel,
        selected: isSelected,
        labelledBy: `${baseId}-tab-${activeMatchingTab.id}`,
      });
    }
    return panels;
  })();

  return (
    <div className={fill ? "flex min-h-0 min-w-0 flex-1 flex-col" : "min-w-0"}>
      <div hidden={hideTabs} className="shrink-0">
        <UnderlineTabs
          ariaLabel={ariaLabel}
          idBase={baseId}
          tabs={tabs.map((tab) => ({
            id: tab.id,
            label: tab.label,
            panelId: `${baseId}-panel-${tab.panelId ?? tab.id}`,
            disabledReason: tab.disabledReason,
          }))}
          activeId={activeTab.id}
          onChange={onChange}
        />
      </div>
      {renderedPanels.map((panel) => (
        <div
          key={panel.id}
          id={`${baseId}-panel-${panel.id}`}
          role="tabpanel"
          aria-labelledby={panel.labelledBy}
          className={
            fill && panel.selected ? "flex min-h-0 min-w-0 flex-1 flex-col" : "min-w-0 pt-4"
          }
          hidden={!panel.selected}
        >
          {panel.panel}
        </div>
      ))}
    </div>
  );
}
