import { useState } from "react";
import { useTranslation } from "react-i18next";
import { useStartupInputWaiting, startupInputGeneration } from "../../hooks/useStartupInputWaiting";
import * as api from "../../services/api";
import { useGroupStore, useUIStore } from "../../stores";
import type { Actor } from "../../types";
import { formatDaemonError } from "../../utils/daemonErrorText";
import { runtimeConfirmationKeys } from "../../utils/runtimeConfirmationKeys";
import { SettingsNotice } from "../modals/settings/SettingsKit";
import { Button } from "../ui/button";

const NOTICE_CLASS = "shrink-0 border-b border-[var(--glass-border-subtle)] px-4 py-2";

/** The running terminal decides the advice, not the next-launch setting. Codex can draw a
 *  composer before it asks the user to sign in, so its input box is no sign of readiness. */
function startupInputHintKey(actor: Actor): string {
  if (actor.runtime_startup_input?.manual_release) return "runtimeStartupInputHintQoder";
  if (actor.effective_runtime === "codex") return "runtimeStartupInputHintCodex";
  return "runtimeStartupInputHint";
}

/** What to do while a prompt waits in this terminal, or after the terminal closed before CCCC
 *  could use it; the header already names the state. The terminal stays the user's own control
 *  surface: the startup release lets CCCC send what is waiting, so it is offered only for after
 *  the chat input box shows. A read-only viewer has no controls, so the paused and startup cases
 *  say nothing more. */
export function ActorRuntimeConfirmationNotice({
  actor,
  groupId,
  readOnly = false,
}: {
  actor: Actor;
  groupId: string;
  readOnly?: boolean;
}) {
  const { t } = useTranslation("actors");
  const startupWaiting = useStartupInputWaiting(groupId, actor);
  const [releasing, setReleasing] = useState(false);
  const showError = useUIStore((state) => state.showError);
  const refreshActors = useGroupStore((state) => state.refreshActors);
  if (actor.runtime_confirmation_required) {
    return (
      <div role="status" data-runtime-confirmation="pending" className={NOTICE_CLASS}>
        <SettingsNotice tone="warning">
          {t(runtimeConfirmationKeys(actor.runtime).hint)}
        </SettingsNotice>
      </div>
    );
  }
  // A retired runtime takes no new work, so neither the startup release nor the paused
  // delivery applies; its terminal stays the user's own.
  if (readOnly || actor.runtime_retired === true) return null;
  if (startupWaiting) {
    const release = async () => {
      const generation = startupInputGeneration(actor);
      if (!generation || releasing) return;
      setReleasing(true);
      try {
        const resp = await api.releaseActorStartupInput(groupId, actor.id, generation);
        if (!resp.ok) showError(formatDaemonError(resp.error));
        await refreshActors(groupId);
      } finally {
        setReleasing(false);
      }
    };
    return (
      <div
        role="status"
        data-runtime-confirmation="startup"
        className={`flex flex-wrap items-center gap-x-3 gap-y-2 ${NOTICE_CLASS}`}
      >
        <SettingsNotice tone="warning" className="flex-1 basis-64">
          {t(startupInputHintKey(actor))}
        </SettingsNotice>
        <Button
          type="button"
          size="sm"
          variant="outline"
          disabled={releasing}
          title={t("runtimeStartupInputReleaseTitle")}
          onClick={() => void release()}
        >
          {t("runtimeStartupInputRelease")}
        </Button>
      </div>
    );
  }
  if (actor.runtime_confirmation_paused === true) {
    return (
      <div role="status" data-runtime-confirmation="paused" className={NOTICE_CLASS}>
        <SettingsNotice tone="warning">
          {t(
            runtimeConfirmationKeys(actor.runtime, actor.runtime_confirmation_pause_reason)
              .pausedHint,
          )}
        </SettingsNotice>
      </div>
    );
  }
  return null;
}
