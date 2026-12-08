import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { GroupCombobox } from "../../components/GroupCombobox";
import { ModalFrame } from "../../components/modals/ModalFrame";
import { BodyPortal } from "../../components/ui/BodyPortal";
import { Button } from "../../components/ui/button";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useOrderedGroups } from "../../hooks/useOrderedGroups";
import { useGroupStore } from "../../stores";

/** Asks which Group's terminal receives a command from an answer that names no Group. */
export function GroupTerminalTargetDialog({
  command,
  isDark,
  onChoose,
  onCancel,
}: {
  command: string;
  isDark: boolean;
  onChoose: (groupId: string) => void;
  onCancel: () => void;
}) {
  const { t } = useTranslation(["chat", "modals", "common"]);
  const groups = useOrderedGroups();
  const selectedGroupId = useGroupStore((state) => state.selectedGroupId);
  const items = useMemo(
    () =>
      groups
        .map((group) => {
          const value = String(group.group_id || "").trim();
          const title = String(group.title || "").trim();
          const topic = String(group.topic || "").trim();
          const label = title || topic || value;
          return {
            value,
            label,
            description: label !== value ? value : undefined,
            keywords: [value, title, topic].filter(Boolean),
          };
        })
        .filter((item) => item.value),
    [groups],
  );
  const [groupId, setGroupId] = useState(() =>
    items.some((item) => item.value === selectedGroupId) ? selectedGroupId : items[0]?.value || "",
  );
  // A Group removed while the dialog is open can no longer be chosen.
  const chosen = items.some((item) => item.value === groupId);
  const { modalRef } = useModalA11y(true, onCancel);
  const titleId = "group-terminal-target-title";
  const label = t("groupTerminal.chooseGroup");

  return (
    <BodyPortal>
      <ModalFrame
        isDark={isDark}
        onClose={onCancel}
        titleId={titleId}
        title={
          <h2 className="text-base font-semibold text-[var(--color-text-primary)]">{label}</h2>
        }
        closeAriaLabel={t("common:close")}
        panelClassName="w-full max-w-md"
        modalRef={modalRef}
        footerActions={
          <div className="flex justify-end gap-2">
            <Button type="button" variant="ghost" onClick={onCancel}>
              {t("common:cancel")}
            </Button>
            <Button
              type="button"
              disabled={!chosen}
              onClick={() => onChoose(groupId)}
              data-group-terminal-target-confirm
            >
              {t("groupTerminal.bring")}
            </Button>
          </div>
        }
      >
        <div className="space-y-3 p-4 sm:p-5">
          <code className="block max-h-24 overflow-y-auto whitespace-pre-wrap break-all rounded-md border border-[var(--glass-border-subtle)] px-3 py-2 font-mono text-xs text-[var(--color-text-primary)]">
            {command}
          </code>
          <GroupCombobox
            items={items}
            value={groupId}
            onChange={setGroupId}
            placeholder={label}
            searchPlaceholder={t("modals:relay.searchDestinationGroup")}
            emptyText={t("modals:relay.noMatchingGroups")}
            ariaLabel={label}
            triggerClassName="glass-input min-h-[44px] pointer-fine:min-h-9 w-full px-3 py-2.5 pointer-fine:py-1.5 text-sm"
            contentClassName="w-[var(--radix-popover-trigger-width)]"
            disabled={items.length === 0}
          />
        </div>
      </ModalFrame>
    </BodyPortal>
  );
}
