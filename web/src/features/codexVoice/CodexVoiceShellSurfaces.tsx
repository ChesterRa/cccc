import type { ReactElement } from "react";
import { CodexVoiceAnalystModal } from "../../components/modals/CodexVoiceAnalystModal";
import { useModalStore } from "../../stores";
import { chetDim } from "../chet/chetLifecycle";
import type { CodexVoiceShellState } from "./useCodexVoiceShell";
import { VoiceCallPanel } from "./VoiceCallPanel";

export function CodexVoiceOverlays({
  voice,
  isDark,
  isSmallScreen,
  onOpenGroupTerminal,
}: {
  voice: CodexVoiceShellState;
  isDark: boolean;
  isSmallScreen: boolean;
  onOpenGroupTerminal?: (groupId: string, command: string, beforeLeave?: () => void) => void;
}) {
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
        settingsForm={voice.analystSettings}
        onSettingsActiveChange={voice.setAnalystSettingsActive}
        onClose={voice.closeDetails}
        onOpenSource={voice.openSourceMessage}
        onOpenGroupTerminal={onOpenGroupTerminal}
      />
      {isSmallScreen && (
        <CodexVoiceCallSurface voice={voice} isDark={isDark} presentation="sheet" />
      )}
    </>
  );
}

export function CodexVoiceCallSurface({
  voice,
  isDark,
  presentation,
  children,
}: {
  voice: CodexVoiceShellState;
  isDark: boolean;
  presentation: "anchored" | "sheet";
  children?: ReactElement;
}) {
  const settingsOpen = useModalStore((state) => state.modals.settings);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  return (
    <VoiceCallPanel
      open={voice.callPanelOpen && !settingsOpen}
      onClose={voice.closeCallPanel}
      controller={voice.controller}
      presentation={presentation}
      isDark={isDark}
      chetDim={chetDim(voice.chet.lifecycle)}
      onStart={() => {
        if (!voice.controller.isEngaged) void voice.controller.start();
      }}
      onOpenMessage={voice.openCallMessage}
      onOpenSource={voice.openSourceMessage}
      onOpenChet={voice.openDetails}
      onOpenVoiceSettings={() =>
        openSettingsTarget({ scope: "global", tab: "voice", voiceSection: "realtime" })
      }
    >
      {children}
    </VoiceCallPanel>
  );
}
