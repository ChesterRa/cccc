import { CodexVoiceDock } from "../../components/layout/CodexVoiceDock";
import { CodexVoiceAnalystModal } from "../../components/modals/CodexVoiceAnalystModal";
import { useModalStore } from "../../stores";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { codexVoiceNeedsAttention } from "./codexVoiceAttention";
import type { CodexVoiceShellState } from "./useCodexVoiceShell";

type SharedProps = { voice: CodexVoiceShellState };

export function CodexVoiceSidebarDock(props: SharedProps & { collapsed: boolean }) {
  const { voice, collapsed } = props;
  return (
    <CodexVoiceDock
      controller={voice.controller}
      chetWorking={voice.chet.working}
      chetAttention={Boolean(voice.chet.status?.start_problem)}
      chetUnread={voice.chet.unread}
      collapsed={collapsed}
      onOpen={voice.openDetails}
      onStart={voice.start}
    />
  );
}

export function CodexVoiceMobileDock(props: SharedProps) {
  const { voice } = props;
  const unattended = useUnattendedStore((state) => state.unattended?.enabled === true);
  const chetAttention = Boolean(voice.chet.status?.start_problem);
  const attention = codexVoiceNeedsAttention({
    controller: voice.controller,
    chetAttention,
    unattended,
  });
  // The phone bar shows while a call, Chet's work, or any attention state is active.
  if (!voice.controller.isEngaged && !voice.chet.working && !attention) return null;
  return (
    <div className="mt-[48px] flex-none md:hidden">
      <CodexVoiceDock
        variant="mobile"
        controller={voice.controller}
        chetWorking={voice.chet.working}
        chetAttention={chetAttention}
        chetUnread={voice.chet.unread}
        onOpen={voice.openDetails}
        onStart={voice.start}
      />
    </div>
  );
}

export function CodexVoiceOverlays(
  props: SharedProps & {
    isDark: boolean;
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
    </>
  );
}
