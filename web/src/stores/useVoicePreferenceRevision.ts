import { create } from "zustand";

/**
 * The newest voice preference revision the host announced during a call, for example after it
 * opened a source's notifications on connect. An open settings view reads the preferences again
 * when this passes the revision it shows.
 */
export const useVoicePreferenceRevision = create<{
  latest: number;
  announce: (revision: number) => void;
}>((set) => ({
  latest: -1,
  announce: (revision) => set((state) => (revision > state.latest ? { latest: revision } : state)),
}));
