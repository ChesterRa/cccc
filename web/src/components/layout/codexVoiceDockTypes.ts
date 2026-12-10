import type { CodexVoiceSessionController } from "../../features/codexVoice/useCodexVoiceSessionController";

export type CodexVoiceDockProps = {
  controller: CodexVoiceSessionController;
  /** Chet has requests that live status may still change. */
  chetWorking?: boolean;
  /** Chet cannot start until the user resolves a recognized host problem. */
  chetAttention?: boolean;
  /** Chet's history holds something new since its conversation was last open here. */
  chetUnread?: boolean;
  collapsed?: boolean;
  variant?: "sidebar" | "mobile";
  isDark: boolean;
  onOpen: () => void;
  onStart: () => void;
  /** Opens a message this page's call recorded or was answered with, in that message's Group. */
  onOpenMessage?: (groupId: string, eventId: string) => void;
  /** Opens the phone sheet that switches who the call talks to. */
  onOpenTargets?: () => void;
};
