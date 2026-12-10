import { useTranslation } from "react-i18next";
import { VoiceWaveformIcon } from "../../components/Icons";
import { Button } from "../../components/ui/button";
import { Dialog, DialogContent, DialogTitle } from "../../components/ui/dialog";
import { sameVoiceTarget, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { VoiceTargetList } from "./VoiceTargetPicker";
import { voiceTargetLabel } from "./voiceTargetText";

/**
 * The phone's voice list, a sheet from the bottom with the same list as the desktop popover.
 * Before a call, choosing someone sets who the call starts with and the button starts it;
 * during this page's call, choosing someone switches the call and closes the sheet.
 */
export function VoiceTargetSheet({
  open,
  onOpenChange,
  controller,
  isDark,
  onStart,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  controller: CodexVoiceSessionController;
  isDark: boolean;
  onStart: () => void;
}) {
  const { t } = useTranslation("chat");
  const target = controller.target;
  const inCall = controller.isEngaged;
  // The same note as the sidebar: a remembered member left the roster, so calls go to Chet.
  const idleReset = useVoiceTargetStore((state) => state.idleReset);
  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent
        className="bottom-0 left-0 top-auto max-h-[85dvh] w-full translate-x-0 translate-y-0 rounded-b-none rounded-t-2xl pb-[max(1rem,env(safe-area-inset-bottom))] md:hidden"
        data-voice-target-sheet
      >
        <DialogTitle className="px-4 pb-2 pt-4 text-base">
          {t("voiceTarget.sheetTitle")}
        </DialogTitle>
        {!inCall && idleReset ? (
          <p className="px-4 pb-2 text-xs text-[var(--color-text-muted)]" data-voice-call-note>
            {t("voiceTarget.reset", { target: voiceTargetLabel(t, idleReset) })}
          </p>
        ) : null}
        <div className="min-h-0 flex-1 overflow-y-auto">
          <VoiceTargetList
            value={target}
            isDark={isDark}
            onChange={(next) => {
              if (!controller.canChooseTarget) return;
              if (!inCall) {
                controller.switchTarget(next);
                return;
              }
              if (!sameVoiceTarget(next, target)) controller.switchTarget(next);
              onOpenChange(false);
            }}
          />
        </div>
        {inCall ? null : (
          <div className="px-3 pt-3">
            <Button
              type="button"
              variant="secondary"
              className="min-h-12 w-full"
              disabled={controller.checking || controller.isStarting}
              onClick={() => {
                onOpenChange(false);
                onStart();
              }}
              data-voice-target-start
            >
              <VoiceWaveformIcon size={18} aria-hidden="true" />
              {t("voiceTarget.start", { target: voiceTargetLabel(t, target) })}
            </Button>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
