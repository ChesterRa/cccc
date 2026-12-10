import { useEffect, useMemo, type ReactElement } from "react";
import { useTranslation } from "react-i18next";
import { ActorAvatar } from "../../components/ActorAvatar";
import {
  GroupCombobox,
  GroupComboboxList,
  type GroupComboboxItem,
} from "../../components/GroupCombobox";
import type { VoiceTarget, VoiceTargetView } from "../../services/api/codexVoice";
import { useGroupStore } from "../../stores/useGroupStore";
import { CHET_TARGET, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import { RUNTIME_INFO } from "../../types";
import { ChetHead } from "../chet/ChetHead";
import { CHET_TARGET_KEY, voiceTargetKey } from "./voiceTargetText";

/**
 * The realtime voice's choices: Chet first, then the members the host can deliver to now,
 * in sections by Group in the sidebar's order. Sections are keyed by Group, so two Groups
 * with the same title stay apart.
 */
function useVoiceTargetOptions(isDark: boolean) {
  const { t } = useTranslation(["chat", "modals"]);
  const roster = useVoiceTargetStore((state) => state.roster);
  const rosterFailed = useVoiceTargetStore((state) => state.rosterFailed);
  const groupOrder = useGroupStore((state) => state.groupOrder);
  return useMemo(() => {
    const views = new Map<string, VoiceTargetView>([[CHET_TARGET_KEY, CHET_TARGET]]);
    const items: GroupComboboxItem[] = [
      {
        value: CHET_TARGET_KEY,
        label: "Chet",
        description: t("modals:chet.subtitle"),
        icon: <ChetHead size={32} />,
      },
    ];
    const rank = new Map(groupOrder.map((groupId, index) => [groupId, index]));
    const groups = [...(roster?.groups ?? [])].sort(
      (left, right) =>
        (rank.get(left.group_id) ?? groupOrder.length) -
          (rank.get(right.group_id) ?? groupOrder.length) ||
        left.group_title.localeCompare(right.group_title),
    );
    for (const group of groups) {
      const groupTitle = group.group_title || group.group_id;
      for (const member of group.members) {
        const view: VoiceTargetView = {
          kind: "member",
          group_id: group.group_id,
          actor_id: member.actor_id,
          name: member.name || member.actor_id,
          group_title: groupTitle,
          runtime: member.runtime,
        };
        const key = voiceTargetKey(view);
        views.set(key, view);
        items.push({
          value: key,
          label: view.name,
          description: RUNTIME_INFO[member.runtime]?.label || member.runtime,
          group: groupTitle,
          groupKey: group.group_id,
          keywords: [groupTitle, member.actor_id],
          icon: <ActorAvatar runtime={member.runtime} title={view.name} isDark={isDark} />,
        });
      }
    }
    const notice = rosterFailed ? (
      <p className="px-3 py-1.5 text-xs text-amber-700 dark:text-amber-300" data-voice-roster-stale>
        {t(roster ? "chat:voiceTarget.stale" : "chat:voiceTarget.unavailable")}
      </p>
    ) : null;
    return { items, views, notice };
  }, [groupOrder, isDark, roster, rosterFailed, t]);
}

type PickerProps = {
  value: VoiceTarget;
  onChange: (target: VoiceTargetView) => void;
  isDark: boolean;
};

/**
 * The voice target list in a popover; the roster is read again each time it opens. A trigger
 * of the caller's own (e.g. the dock's key) replaces the default label and caret.
 */
export function VoiceTargetPicker({
  value,
  onChange,
  isDark,
  disabled,
  trigger,
}: PickerProps & { disabled?: boolean; trigger?: ReactElement }) {
  const { t } = useTranslation("chat");
  const refresh = useVoiceTargetStore((state) => state.refresh);
  const { items, views, notice } = useVoiceTargetOptions(isDark);
  return (
    <GroupCombobox
      items={items}
      value={voiceTargetKey(value)}
      onChange={(key) => {
        const view = views.get(key);
        if (view) onChange(view);
      }}
      onOpenChange={(open) => {
        if (open) void refresh();
      }}
      disabled={disabled}
      placeholder={t("voiceTarget.pick")}
      searchPlaceholder={t("voiceTarget.search")}
      emptyText={t("voiceTarget.empty")}
      ariaLabel={t("voiceTarget.pick")}
      trigger={trigger}
      contentClassName="min-w-[16rem]"
      // Long names wrap, so two that differ only at the end can be told apart.
      wrapOptionLabels
      notice={notice}
    />
  );
}

/** The same list placed in a sheet; the roster is read again when it appears. */
export function VoiceTargetList({ value, onChange, isDark }: PickerProps) {
  const { t } = useTranslation("chat");
  const refresh = useVoiceTargetStore((state) => state.refresh);
  const { items, views, notice } = useVoiceTargetOptions(isDark);
  useEffect(() => {
    void refresh();
  }, [refresh]);
  return (
    <GroupComboboxList
      items={items}
      value={voiceTargetKey(value)}
      onSelect={(key) => {
        const view = views.get(key);
        if (view) onChange(view);
      }}
      searchPlaceholder={t("voiceTarget.search")}
      emptyText={t("voiceTarget.empty")}
      ariaLabel={t("voiceTarget.pick")}
      wrapOptionLabels
      notice={notice}
    />
  );
}
