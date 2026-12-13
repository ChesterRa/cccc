import { useTranslation } from "react-i18next";
import { useCopyFeedback } from "../../hooks/useCopyFeedback";
import { useModalA11y } from "../../hooks/useModalA11y";
import { useChatObscuringViewOnPhone } from "../../hooks/useChatObscuringView";
import { useIMEComposition } from "../../hooks/useIMEComposition";
import { Button } from "../ui/button";
import { Input } from "../ui/input";
import { Surface } from "../ui/surface";
import { Textarea } from "../ui/textarea";
import { HoverTooltip } from "../HoverTooltip";
import { ModalFrame } from "./ModalFrame";
import { PendingJumpNotice } from "./PendingJumpNotice";

export interface GroupEditModalProps {
  isOpen: boolean;
  isDark: boolean;
  busy: string;
  groupId: string;
  ccccHome: string;
  projectRoot: string;
  title: string;
  topic: string;
  onChangeTitle: (title: string) => void;
  onChangeTopic: (topic: string) => void;
  onSave: () => void;
  onCancel: () => void;
  onReset: () => void;
  onDelete: () => void;
}

export function GroupEditModal({
  isOpen,
  isDark,
  busy,
  groupId,
  ccccHome,
  projectRoot,
  title,
  topic,
  onChangeTitle,
  onChangeTopic,
  onSave,
  onCancel,
  onReset,
  onDelete,
}: GroupEditModalProps) {
  const { t } = useTranslation("modals");
  useChatObscuringViewOnPhone(isOpen);
  const copyWithFeedback = useCopyFeedback();
  const { modalRef } = useModalA11y(isOpen, onCancel);
  const imeTitle = useIMEComposition({ value: title, onChange: onChangeTitle });
  const imeTopic = useIMEComposition({ value: topic, onChange: onChangeTopic });
  if (!isOpen) return null;

  const homeRoot = String(ccccHome || "").trim();
  const gid = String(groupId || "").trim();
  const groupDataDir = homeRoot && gid ? `${homeRoot}/groups/${gid}` : "";
  const groupConfigFile = groupDataDir ? `${groupDataDir}/group.yaml` : "";
  const groupLedgerFile = groupDataDir ? `${groupDataDir}/ledger.jsonl` : "";
  const metadataRows = [
    {
      label: t("groupEdit.groupId"),
      value: groupId || "—",
      copyValue: groupId,
      title: t("groupEdit.copyGroupId"),
    },
    {
      label: t("groupEdit.projectRoot"),
      value: projectRoot || t("groupEdit.noScopeAttached"),
      copyValue: projectRoot,
      title: t("groupEdit.copyProjectRoot"),
    },
    {
      label: t("groupEdit.groupDataDirectory"),
      value: groupDataDir || "—",
      copyValue: groupDataDir,
      title: t("groupEdit.copyDataDir"),
    },
    {
      label: t("groupEdit.groupConfigFile"),
      value: groupConfigFile || "—",
      copyValue: groupConfigFile,
      title: t("groupEdit.copyConfigFile"),
    },
    {
      label: t("groupEdit.groupLedgerFile"),
      value: groupLedgerFile || "—",
      copyValue: groupLedgerFile,
      title: t("groupEdit.copyLedgerFile"),
    },
  ];

  return (
    <ModalFrame
      isOpen={isOpen}
      isDark={isDark}
      onClose={onCancel}
      titleId="group-edit-title"
      title={
        <div className="text-xl font-semibold text-[var(--color-text-primary)]">
          {t("groupEdit.title")}
        </div>
      }
      closeAriaLabel={t("common:close")}
      panelClassName="w-full h-full sm:h-auto sm:max-w-2xl sm:mt-12 sm:max-h-[calc(100dvh-6rem)]"
      modalRef={modalRef}
      footerActions={
        <div className="flex w-full flex-col-reverse gap-3 pb-2 sm:flex-row sm:items-center sm:justify-between">
          <div className="flex flex-col gap-2 w-full sm:w-auto">
            <div className="grid grid-cols-2 gap-3 sm:flex sm:flex-row">
              <HoverTooltip label={t("groupEdit.resetHint")}>
                {(getReferenceProps, setReference) => (
                  <span
                    ref={setReference}
                    {...getReferenceProps({ className: "inline-flex w-full sm:w-auto" })}
                  >
                    <Button
                      type="button"
                      variant="outline"
                      className="w-full sm:w-auto transition-all ease-spring duration-300"
                      onClick={onReset}
                      disabled={busy === "group-reset"}
                    >
                      {t("groupEdit.resetGroup")}
                    </Button>
                  </span>
                )}
              </HoverTooltip>
              <HoverTooltip label={t("groupEdit.deleteTitle")}>
                {(getReferenceProps, setReference) => (
                  <span
                    ref={setReference}
                    {...getReferenceProps({ className: "inline-flex w-full sm:w-auto" })}
                  >
                    <Button
                      type="button"
                      variant="destructive"
                      className="w-full sm:w-auto transition-all ease-spring duration-300"
                      onClick={onDelete}
                      disabled={busy === "group-delete"}
                    >
                      {t("groupEdit.deleteGroup")}
                    </Button>
                  </span>
                )}
              </HoverTooltip>
            </div>
          </div>
          <div className="grid grid-cols-2 gap-3 w-full sm:flex sm:flex-row sm:w-auto sm:justify-end">
            <Button
              type="button"
              variant="secondary"
              className="w-full sm:w-auto transition-all ease-spring duration-300"
              onClick={onCancel}
            >
              {t("common:cancel")}
            </Button>
            <Button
              type="button"
              className="w-full sm:w-auto font-semibold transition-all ease-spring duration-300"
              onClick={onSave}
              disabled={!title.trim() || busy === "group-update"}
            >
              {t("common:save")}
            </Button>
          </div>
        </div>
      }
    >
      <div className="scrollbar-hide flex-1 overflow-y-auto bg-[var(--color-bg-primary)] px-6 pb-6 pt-4 sm:px-7 sm:pb-7 sm:pt-5">
        <div className="space-y-5">
          <div>
            <label className="mb-2 block text-xs font-medium uppercase tracking-[0.08em] text-[var(--color-text-muted)]">
              {t("groupEdit.nameLabel")}
            </label>
            <Input
              className="min-h-[44px]"
              value={imeTitle.value}
              onChange={imeTitle.onChange}
              onCompositionStart={imeTitle.onCompositionStart}
              onCompositionEnd={imeTitle.onCompositionEnd}
              placeholder={t("groupEdit.groupNamePlaceholder")}
            />
          </div>
          <div>
            <label className="mb-2 block text-xs font-medium uppercase tracking-[0.08em] text-[var(--color-text-muted)]">
              {t("groupEdit.descriptionLabel")}
            </label>
            <Textarea
              className="min-h-[92px] resize-none text-sm leading-6"
              value={imeTopic.value}
              onChange={imeTopic.onChange}
              onCompositionStart={imeTopic.onCompositionStart}
              onCompositionEnd={imeTopic.onCompositionEnd}
              placeholder={t("groupEdit.descriptionPlaceholder")}
            />
          </div>
          <Surface
            className="overflow-hidden border-black/8 bg-[linear-gradient(180deg,rgba(255,255,255,0.995),rgba(250,248,245,0.96))] shadow-[0_24px_60px_-40px_rgba(15,23,42,0.18)] dark:border-white/10 dark:bg-[linear-gradient(180deg,rgba(24,26,31,0.9),rgba(13,14,18,0.98))]"
            padding="none"
          >
            <div
              className="border-b border-[var(--glass-border-subtle)] px-5 py-4 sm:px-6 bg-[rgba(18,18,20,0.018)] dark:bg-white/[0.03]"
              data-panel-head
            >
              <div className="text-sm font-semibold text-[var(--color-text-primary)]">
                {t("groupEdit.projectRoot")}
              </div>
              <div className="mt-1 text-xs text-[var(--color-text-muted)]">
                {t("groupEdit.groupDataDirectory")} / {t("groupEdit.groupConfigFile")} /{" "}
                {t("groupEdit.groupLedgerFile")}
              </div>
            </div>
            <div className="divide-y divide-[var(--glass-border-subtle)]">
              {metadataRows.map((row) => (
                <div
                  key={row.label}
                  className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-x-3 gap-y-1 px-5 py-3 sm:grid-cols-[140px_minmax(0,1fr)_auto] sm:gap-x-4 sm:px-6"
                >
                  <div className="col-start-1 row-start-1 text-[11px] font-medium uppercase tracking-[0.08em] text-[var(--color-text-muted)]">
                    {row.label}
                  </div>
                  {/* Paths of one Group differ only at the end; wrap anywhere so the whole value shows. */}
                  <div className="col-span-2 row-start-2 min-w-0 font-mono text-[13px] leading-6 text-[var(--color-text-primary)] [overflow-wrap:anywhere] sm:col-span-1 sm:col-start-2 sm:row-start-1">
                    {row.value}
                  </div>
                  <Button
                    className="col-start-2 row-start-1 sm:col-start-3"
                    size="sm"
                    variant="outline"
                    onClick={async () => {
                      const ok = await copyWithFeedback(row.copyValue, {
                        successMessage: t("common:copied"),
                        errorMessage: t("common:copyFailed"),
                      });
                      if (!ok) return;
                    }}
                    disabled={!row.copyValue}
                    title={row.title}
                    type="button"
                  >
                    {t("common:copy")}
                  </Button>
                </div>
              ))}
            </div>
          </Surface>
        </div>
      </div>
      <PendingJumpNotice />
    </ModalFrame>
  );
}
