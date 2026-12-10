import { CodexVoiceAudioSettings } from "./CodexVoiceAudioSettings";
import { CodexVoicePreferenceFields } from "./CodexVoicePreferenceFields";
import { useVoicePreferences } from "./useVoicePreferences";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

type Props = { active: boolean; controller: CodexVoiceSessionController };

/**
 * Realtime calls in Voice settings: the call's service and speaking voice, then what the voice
 * reads out. Both apply whoever the call talks to; Chet's own runtime lives in Chet's settings.
 */
export function CodexVoiceSettingsPanel({ active, controller }: Props) {
  const preferences = useVoicePreferences(active);
  return (
    <section
      className="@container/voice-settings min-w-0 space-y-5"
      data-codex-voice-settings-panel="true"
    >
      <div className="min-w-0 space-y-5">
        <CodexVoiceAudioSettings controller={controller} />
        <CodexVoicePreferenceFields preferences={preferences} section="audio" />
      </div>
      <div className="min-w-0">
        <CodexVoicePreferenceFields preferences={preferences} section="notifications" />
      </div>
    </section>
  );
}
