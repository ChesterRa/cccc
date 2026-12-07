import { useEffect } from "react";
import * as api from "../services/api";
import { invalidateGroupsRead } from "../services/api/base";
import {
  composerDraftEntryKey,
  createComposerDraftWriter,
  dropOtherComposerDraftEntries,
  takeComposerDraftEntries,
} from "../stores/composerDraftKeep";
import { useComposerStore } from "../stores/useComposerStore";
import { useUIStore } from "../stores/useUIStore";

// Module state, so it survives the sign-in gate unmounting and remounting the app: the
// credential whose unsent work this page holds, and the one whose kept drafts were read back.
let pageOwner: string | null = null;
let restoredFor: string | null = null;

// Groups whose composer the user changed since the page loaded, or since another credential took
// it. A read-back that arrives later must not undo those changes, including a message already
// sent or a composer the user emptied. A task view's own prefix is not the user's change.
const touchedGroups = new Set<string>();
// While a confirmed credential's kept drafts are being read back, the first change to a Group
// already removes that Group's kept entry: a send or an emptied composer must not come back on a
// later load, even if this read-back never finishes.
let readingBack: Storage | null = null;
useComposerStore.subscribe((state, previous) => {
  if (state.personEpoch !== previous.personEpoch) {
    touchedGroups.clear();
    return;
  }
  const groupId = state.activeGroupId;
  if (!groupId || groupId !== previous.activeGroupId) return;
  const prefixSet = Boolean(state.taskPrefillId) && state.taskPrefillId !== previous.taskPrefillId;
  const prefixLeft =
    Boolean(previous.taskPrefillId) && !state.taskPrefillId && state.composerText === "";
  if (
    (state.composerText !== previous.composerText && !prefixSet && !prefixLeft) ||
    state.composerFiles !== previous.composerFiles ||
    state.toText !== previous.toText ||
    state.messageMode !== previous.messageMode ||
    state.replyTarget !== previous.replyTarget ||
    state.quotedPresentationRef !== previous.quotedPresentationRef ||
    state.quotedVoiceDocumentRef !== previous.quotedVoiceDocumentRef ||
    state.destGroupId !== previous.destGroupId
  ) {
    touchedGroups.add(groupId);
    try {
      readingBack?.removeItem(composerDraftEntryKey(groupId));
    } catch {
      void 0;
    }
  }
});

function tabStorage(): Storage | null {
  try {
    const storage = window.sessionStorage;
    void storage.length;
    return storage;
  } catch {
    return null;
  }
}

/**
 * The Web confirmed which credential this browser holds. A different credential than the one this
 * page belonged to drops the previous person's unsent work at once, before anything shows it; the
 * same credential keeps it. The sign-in gate calls this before it admits the app.
 */
export function adoptPageCredential(key: string | null): void {
  if (!key) return;
  if (pageOwner !== null && pageOwner !== key) {
    useComposerStore.getState().forgetPersonDrafts();
    restoredFor = null;
  }
  pageOwner = key;
}

/**
 * Keep the signed-in credential's unsent composer text across a reload of this tab.
 *
 * Order matters: the composer is empty until the kept drafts are read back, so nothing is
 * written before that, or the empty composer would delete them. The read waits for the
 * credential and a Group list read with it, and drops entries another credential left.
 */
export function useComposerDraftKeep(enabled: boolean): void {
  const key = useUIStore((state) => state.webIdentityKey);
  useEffect(() => {
    if (!enabled || !key) return;
    adoptPageCredential(key);
    const found = tabStorage();
    if (!found) return;
    const storage: Storage = found;
    const credential: string = key;

    let stopped = false;
    let unsubscribe: (() => void) | null = null;
    const arm = () => {
      try {
        const write = createComposerDraftWriter(storage, key);
        write(useComposerStore.getState());
        // A change made after another credential took the page waits for this writer to stop.
        unsubscribe = useComposerStore.subscribe((state) => {
          if (pageOwner === credential) write(state);
        });
      } catch {
        // Storage that cannot be read keeps drafts in memory only, as before.
      }
    };
    if (restoredFor === key) {
      // The same credential is back, for example after signing in again: its work is in memory.
      arm();
      return () => {
        stopped = true;
        unsubscribe?.();
      };
    }

    try {
      dropOtherComposerDraftEntries(storage, key);
      for (const groupId of touchedGroups) storage.removeItem(composerDraftEntryKey(groupId));
    } catch {
      return;
    }
    readingBack = storage;
    async function readBack(): Promise<void> {
      // The Group list read is shared for a second without regard to the credential.
      invalidateGroupsRead();
      const response = await api.fetchGroups().catch(() => null);
      if (stopped || useUIStore.getState().webIdentityKey !== credential) return;
      // Without a list read for this credential nothing is restored or written on this page; the
      // kept entries stay for the next load. A retry here could race a session re-read.
      if (!response?.ok) return;
      const visible = new Set(
        (response.result?.groups ?? [])
          .map((group) => String(group.group_id || "").trim())
          .filter(Boolean),
      );
      try {
        const kept = takeComposerDraftEntries(storage, credential, visible);
        for (const groupId of touchedGroups) delete kept[groupId];
        useComposerStore.getState().restoreDrafts(kept);
      } catch {
        return;
      }
      readingBack = null;
      restoredFor = credential;
      arm();
    }
    void readBack();
    return () => {
      stopped = true;
      if (readingBack === storage) readingBack = null;
      unsubscribe?.();
    };
  }, [enabled, key]);
}

/** Test seam: forget which credential this page belonged to. */
export function resetComposerDraftKeepForTests(): void {
  pageOwner = null;
  restoredFor = null;
  readingBack = null;
  touchedGroups.clear();
}
