import { useEffect } from "react";
import * as api from "../services/api";
import { invalidateGroupsRead } from "../services/api/base";
import {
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
useComposerStore.subscribe((state, previous) => {
  if (state.personEpoch !== previous.personEpoch) {
    touchedGroups.clear();
    return;
  }
  const groupId = state.activeGroupId;
  if (groupId !== previous.activeGroupId) return;
  // Dictation can finish in the original Group after the user has left it.
  if (state.drafts !== previous.drafts) {
    for (const [id, draft] of Object.entries(state.drafts)) {
      if (draft.composerText !== previous.drafts[id]?.composerText) touchedGroups.add(id);
    }
  }
  if (!groupId) return;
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
 * Until this credential's Group list is available, save only what the user has changed.
 * An empty composer in an untouched Group may still have a draft waiting to be restored.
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
    const arm = (only?: ReadonlySet<string>) => {
      unsubscribe?.();
      try {
        const write = createComposerDraftWriter(storage, credential);
        write(useComposerStore.getState(), only);
        unsubscribe = useComposerStore.subscribe((state, previous) => {
          if (pageOwner !== credential) return;
          // Forgetting a credential clears all of its drafts, even during the first read.
          write(state, state.personEpoch === previous.personEpoch ? only : undefined);
        });
      } catch {
        // Storage that cannot be read keeps drafts in memory only, as before.
      }
    };
    async function readBack(): Promise<void> {
      // The Group list read is shared for a second without regard to the credential.
      invalidateGroupsRead();
      const response = await api.fetchGroups().catch(() => null);
      if (
        stopped ||
        pageOwner !== credential ||
        useUIStore.getState().webIdentityKey !== credential
      )
        return;
      if (!response?.ok || !Array.isArray(response.result?.groups)) return;
      const visible = new Set(
        response.result.groups.map((group) => String(group.group_id || "").trim()).filter(Boolean),
      );
      try {
        const kept = takeComposerDraftEntries(storage, credential, visible);
        for (const groupId of touchedGroups) delete kept[groupId];
        useComposerStore.getState().restoreDrafts(kept);
      } catch {
        return;
      }
      restoredFor = credential;
      // The read can remove entries, so start with a fresh view of storage.
      arm();
    }
    if (restoredFor === key) {
      arm();
    } else {
      try {
        dropOtherComposerDraftEntries(storage, key);
      } catch {
        return;
      }
      arm(touchedGroups);
      void readBack();
    }
    return () => {
      stopped = true;
      unsubscribe?.();
    };
  }, [enabled, key]);
}

/** Test seam: forget which credential this page belonged to. */
export function resetComposerDraftKeepForTests(): void {
  pageOwner = null;
  restoredFor = null;
  touchedGroups.clear();
}
