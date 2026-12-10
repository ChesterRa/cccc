import { useTranslation } from "react-i18next";
import { CodexVoiceDock } from "../../components/layout/CodexVoiceDock";
import { VoiceWaveformIcon } from "../../components/Icons";
import { IconButton } from "../../components/ui/icon-button";
import { CodexVoiceAnalystModal } from "../../components/modals/CodexVoiceAnalystModal";
import { useModalStore } from "../../stores";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { codexVoiceNeedsAttention } from "./codexVoiceAttention";
import type { CodexVoiceShellState } from "./useCodexVoiceShell";
import { VoiceTargetSheet } from "./VoiceTargetSheet";
import { voiceTargetLabel } from "./voiceTargetText";

type SharedProps = { voice: CodexVoiceShellState; isDark: boolean };

export function CodexVoiceSidebarDock(props: SharedProps & { collapsed: boolean }) {
  const { voice, collapsed, isDark } = props;
  return (
    <CodexVoiceDock
      controller={voice.controller}
      chetWorking={voice.chet.working}
      chetAttention={Boolean(voice.chet.status?.start_problem)}
      chetUnread={voice.chet.unread}
      collapsed={collapsed}
      isDark={isDark}
      onOpen={voice.openDetails}
      onStart={voice.start}
      onOpenMessage={voice.openCallMessage}
    />
  );
}

export function CodexVoiceMobileDock(props: SharedProps) {
  const { voice, isDark } = props;
  const unattended = useUnattendedStore((state) => state.unattended?.enabled === true);
  const chetAttention = Boolean(voice.chet.status?.start_problem);
  const attention = codexVoiceNeedsAttention({
    controller: voice.controller,
    chetAttention,
    unattended,
  });
  // The phone bar shows while a call, Chet's work or any attention state is active; the
  // header's voice key starts calls the rest of the time.
  if (!voice.controller.isEngaged && !voice.chet.working && !attention) return null;
  return (
    <div className="mt-[48px] flex-none md:hidden">
      <CodexVoiceDock
        variant="mobile"
        controller={voice.controller}
        chetWorking={voice.chet.working}
        chetAttention={chetAttention}
        chetUnread={voice.chet.unread}
        isDark={isDark}
        onOpen={voice.openDetails}
        onStart={voice.start}
        onOpenMessage={voice.openCallMessage}
        onOpenTargets={voice.openTargets}
      />
    </div>
  );
}

/** The phone header's voice key: the same place on every page, opening the voice list. */
export function CodexVoiceHeaderKey({ voice }: { voice: CodexVoiceShellState }) {
  const { t } = useTranslation("chat");
  const { controller } = voice;
  const label = controller.isEngaged
    ? t("voiceTarget.pick")
    : t("voiceTarget.start", { target: voiceTargetLabel(t, controller.target) });
  return (
    <IconButton
      type="button"
      variant="ghost"
      // Below 360 px the Presentation key moves into the ⋮ menu to leave this key its place.
      className="shrink-0 h-[44px] w-[44px] text-[var(--color-text-secondary)] md:hidden data-[engaged]:text-[var(--color-accent-primary)]"
      onClick={voice.openTargets}
      disabled={!controller.canChooseTarget}
      label={label}
      data-engaged={controller.isEngaged || undefined}
      data-voice-header-key
    >
      <VoiceWaveformIcon size={18} />
    </IconButton>
  );
}

export function CodexVoiceOverlays(
  props: SharedProps & {
    isSmallScreen: boolean;
    onOpenSource?: (groupId: string, eventId: string) => void;
    onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
  },
) {
  const { voice, isDark, isSmallScreen } = props;
  const settingsOpen = useModalStore((state) => state.modals.settings);
  return (
    <>
      <audio ref={voice.controller.audioRef} autoPlay playsInline className="hidden" />
      <CodexVoiceAnalystModal
        isOpen={voice.detailsOpen && !settingsOpen}
        isDark={isDark}
        isSmallScreen={isSmallScreen}
        controller={voice.controller}
        chet={voice.chet}
        onClose={voice.closeDetails}
        onOpenSource={props.onOpenSource}
        onOpenGroupTerminal={props.onOpenGroupTerminal}
      />
      <VoiceTargetSheet
        open={voice.targetsOpen && isSmallScreen && voice.controller.canChooseTarget}
        onOpenChange={voice.setTargetsOpen}
        controller={voice.controller}
        isDark={isDark}
        onStart={voice.start}
      />
    </>
  );
}
