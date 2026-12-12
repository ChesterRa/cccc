import { useTranslation } from "react-i18next";
import { EditIcon, PlusIcon, RefreshIcon, StopIcon } from "../../components/Icons";
import { ActorMenu, actorMenuItemClass } from "../../components/agentTerminal/ActorMenu";
import { Button } from "../../components/ui/button";
import { Switch } from "../../components/ui/switch";
import { buttonVariants } from "../../components/ui/button-variants";
import { cn } from "../../lib/utils";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { ChetLifecycleKey } from "./ChetLifecycleKey";
import { useChetRestart } from "./useChetRestart";
import type { ChetConversation } from "./useChetConversation";

type Props = { controller: CodexVoiceSessionController; chet: ChetConversation };

export function ChetUnattendedSwitch() {
  const { t } = useTranslation("modals");
  const unattended = useUnattendedStore((state) => state.unattended);
  const unattendedSaving = useUnattendedStore((state) => state.saving);
  const unattendedError = useUnattendedStore((state) => state.error);
  const setUnattended = useUnattendedStore((state) => state.setEnabled);
  return (
    <label
      className="flex shrink-0 cursor-pointer items-center gap-1 whitespace-nowrap text-xs sm:gap-1.5 text-[var(--color-text-secondary)]"
      title={
        unattendedError
          ? t("modals:chet.unattendedFailed", { error: unattendedError })
          : t("modals:chet.unattendedHint")
      }
      data-unattended={unattended?.enabled ? "on" : "off"}
    >
      <span className={unattendedError ? "text-rose-500" : undefined}>
        {t("modals:chet.unattended")}
      </span>
      <Switch
        checked={Boolean(unattended?.enabled)}
        disabled={!unattended || unattendedSaving}
        onChange={(event) => void setUnattended(event.target.checked)}
        aria-label={t("modals:chet.unattended")}
      />
    </label>
  );
}

// Both layouts must respect the same session locks and confirmations.
function useSessionActions({ controller, chet }: Props) {
  const { t } = useTranslation(["modals", "actors"]);
  const restart = useChetRestart(controller, chet);
  const busy = chet.lifecycleAction !== null || chet.lifecycle !== "running";
  const callHint = controller.isEngaged ? t("modals:chet.callHoldsChet") : undefined;
  const newHint = chet.status?.restart_required
    ? t("modals:chet.edit.restartRequired")
    : (callHint ?? (controller.analystWorking ? t("modals:chet.newSessionWorking") : undefined));
  return {
    busy,
    stop: () => void chet.stopChet(),
    restart,
    restartLabel:
      chet.lifecycleAction === "restart" ? t("modals:chet.restarting") : t("actors:relaunch"),
    restartProps: { disabled: busy || controller.isEngaged, title: callHint },
    newProps: {
      disabled:
        busy ||
        controller.isEngaged ||
        controller.analystWorking ||
        !!chet.status?.restart_required,
      title: newHint,
    },
    newSession: () => {
      if (window.confirm(t("modals:codexVoiceNewAnalystConfirm"))) {
        void controller.startNewAnalyst();
      }
    },
  };
}

// The narrow panel keeps Launch, Actions and Retry stop in the same place.
const actionSize = "w-[82px] shrink-0 gap-1 !px-1 max-sm:min-h-11 sm:ml-2 sm:w-[94px]";
const menuTrigger = cn(buttonVariants({ variant: "outline", size: "sm" }), actionSize);
const itemClass = `${actorMenuItemClass} max-sm:min-h-11`;

export function ChetHeadActions({ controller, chet }: Props) {
  const { t } = useTranslation(["modals", "actors"]);
  const actions = useSessionActions({ controller, chet });
  return (
    <ChetLifecycleKey chet={chet} className={actionSize}>
      <ActorMenu
        label={t("actors:actorControls", { actor: "Chet" })}
        triggerText={t("modals:chet.lifecycle.actions")}
        triggerClassName={menuTrigger}
        disabled={actions.busy}
      >
        {(run) => (
          <>
            {controller.analyst ? (
              <button
                type="button"
                className={itemClass}
                data-chet-menu="new-session"
                {...actions.newProps}
                onClick={() => run(actions.newSession)}
              >
                {t("actors:newSession")}
              </button>
            ) : null}
            {chet.status?.generation ? (
              <button
                type="button"
                className={itemClass}
                data-chet-menu="restart"
                {...actions.restartProps}
                onClick={() => run(actions.restart)}
              >
                {actions.restartLabel}
              </button>
            ) : null}
            <hr className="my-1 border-t border-[var(--glass-border-subtle)]" />
            <button
              type="button"
              className={itemClass}
              data-chet-menu="stop"
              data-chet-stop
              disabled={actions.busy}
              onClick={() => run(actions.stop)}
            >
              {t("modals:chet.lifecycle.stop")}
            </button>
          </>
        )}
      </ActorMenu>
    </ChetLifecycleKey>
  );
}

// An adjusted split can leave just 300px when Activity closes. Keep Stop explicit
// and shorten the other keys to their member icons before they crowd it out.
const keyClass = "shrink-0 @max-[620px]/chet:!px-2";
const labelClass = "@max-[520px]/chet:hidden";

export function ChetActionBar({
  controller,
  chet,
  onEdit,
  interrupt,
}: Props & { onEdit(): void; interrupt?: () => void }) {
  const { t } = useTranslation(["modals", "actors", "common"]);
  const actions = useSessionActions({ controller, chet });
  return (
    <footer
      data-chet-actions
      className="@container/chet terminal-actions glass-header flex-none select-none border-t"
    >
      <div className="flex items-center gap-2 px-5 py-[9px] @max-[620px]/chet:gap-1.5 @max-[620px]/chet:px-3 @max-[360px]/chet:gap-1 @max-[360px]/chet:px-1 overflow-x-auto">
        <ChetLifecycleKey chet={chet} className={keyClass} size="default">
          <Button
            type="button"
            variant="outline"
            data-lcd-key
            data-chet-stop
            className={keyClass}
            disabled={actions.busy}
            onClick={actions.stop}
          >
            <StopIcon size={16} />
            {t("modals:chet.lifecycle.stop")}
          </Button>
          <Button
            type="button"
            variant="ghost"
            data-lcd-key
            className={keyClass}
            title={t("actors:sendInterruptTitle")}
            aria-label={t("actors:sendInterruptLabel")}
            disabled={actions.busy || !interrupt}
            onClick={interrupt}
          >
            ⌃C
          </Button>
          {chet.status?.generation ? (
            <Button
              type="button"
              variant="outline"
              data-lcd-key
              className={keyClass}
              {...actions.restartProps}
              title={actions.restartProps.title ?? actions.restartLabel}
              aria-label={actions.restartLabel}
              onClick={actions.restart}
            >
              <RefreshIcon size={16} />
              <span className={labelClass}>{actions.restartLabel}</span>
            </Button>
          ) : null}
          {controller.analyst ? (
            <Button
              type="button"
              variant="outline"
              data-lcd-key
              className={keyClass}
              {...actions.newProps}
              title={actions.newProps.title ?? t("actors:newSession")}
              aria-label={t("actors:newSession")}
              onClick={actions.newSession}
            >
              <PlusIcon size={16} />
              <span className={labelClass}>{t("actors:newSession")}</span>
            </Button>
          ) : null}
        </ChetLifecycleKey>
        <Button
          type="button"
          variant="ghost"
          className={keyClass}
          data-lcd-key
          data-chet-edit-key
          title={t("modals:chet.edit.menu")}
          aria-label={t("modals:chet.edit.menu")}
          onClick={onEdit}
        >
          <EditIcon size={16} />
          <span className={labelClass}>{t("common:edit")}</span>
        </Button>
      </div>
    </footer>
  );
}
