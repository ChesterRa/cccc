import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import {
  fetchVoicePreferences,
  saveVoicePreferences,
  type VoicePreferences,
} from "../../services/api/codexVoice";
import { useVoicePreferenceRevision } from "../../stores/useVoicePreferenceRevision";

type SetPreferences = Dispatch<SetStateAction<VoicePreferences | null>>;

/** Shows a snapshot unless a newer revision is already shown: reads and saves can land late. */
function applySnapshot(setValue: SetPreferences, next: VoicePreferences): void {
  setValue((current) => (current && current.revision > next.revision ? current : next));
}

function readPreferences(
  setValue: SetPreferences,
  setError: Dispatch<SetStateAction<string>>,
  cancelled: () => boolean,
): void {
  void fetchVoicePreferences()
    .then((response) => {
      if (cancelled()) return;
      if (response.ok) {
        applySnapshot(setValue, response.result.preferences);
        setError("");
      } else setError(response.error.message);
    })
    .catch((error: unknown) => {
      if (!cancelled()) setError(String(error));
    });
}

export function useVoicePreferences(active: boolean) {
  const [value, setValue] = useState<VoicePreferences | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const lock = useRef(false);
  // The host announces each newer revision (it opened a source on connect, say). The view chases
  // the newest one: every newer announcement reads again, even while an earlier read is out.
  const announced = useVoicePreferenceRevision((state) => state.latest);
  const chase = active && value !== null && announced > value.revision ? announced : null;
  useEffect(() => {
    if (!active) return;
    let cancelled = false;
    readPreferences(setValue, setError, () => cancelled);
    return () => {
      cancelled = true;
    };
  }, [active]);
  useEffect(() => {
    if (chase === null) return;
    readPreferences(setValue, setError, () => false);
  }, [chase]);
  const change = async (patch: Partial<VoicePreferences>) => {
    if (!value || lock.current) return;
    lock.current = true;
    setSaving(true);
    setSaved(false);
    setError("");
    try {
      const response = await saveVoicePreferences({ ...value, ...patch });
      if (response.ok) {
        applySnapshot(setValue, response.result.preferences);
        setSaved(true);
      } else {
        setError(response.error.message);
        if (response.error.code === "voice_preferences_conflict") {
          const fresh = await fetchVoicePreferences();
          if (fresh.ok) applySnapshot(setValue, fresh.result.preferences);
        }
      }
    } catch (error) {
      setError(String(error));
    } finally {
      lock.current = false;
      setSaving(false);
    }
  };
  return { value, saving, saved, error, change };
}
