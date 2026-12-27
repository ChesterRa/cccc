import { create } from "zustand";

/** CCCC now serves another page than the one on screen, as after an update. */
export const usePageOutdated = create<{ outdated: boolean }>(() => ({ outdated: false }));
