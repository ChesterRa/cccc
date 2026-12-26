import { useEffect, useLayoutEffect, useMemo, useState, type ReactNode } from "react";
import { useComposerStore } from "../../stores/useComposerStore";
import { beginPendingPageWork, usePendingPageWork } from "../../stores/usePendingPageWork";
import { PendingSummaryContext } from "./context";
import { createPendingReplyStore, hasUnsentReplyDraft, PendingReplyStoreContext } from "./store";
import { usePendingSummary } from "./usePendingSummary";

/** State is scoped to the authenticated app, not persisted in the browser. */
export function PendingReplyProvider({
  enabled,
  embedded = false,
  groupIds,
  children,
}: {
  enabled: boolean;
  embedded?: boolean;
  groupIds: readonly string[];
  children: ReactNode;
}) {
  const [store] = useState(createPendingReplyStore);
  const { summaries, refresh, attended, forgetPerson } = usePendingSummary(enabled, groupIds);
  const denied = Object.values(summaries).some((summary) => summary.accessDenied);
  const value = useMemo(() => ({ summaries, refresh, attended }), [summaries, refresh, attended]);
  const key = JSON.stringify([...new Set(groupIds.filter(Boolean))].sort());
  // Drafts and what was read outlive a virtual row, but never the page credential.
  useLayoutEffect(() => {
    if (!enabled || denied) return;
    const hasUnsentReply = () => hasUnsentReplyDraft(store.getState().entries);
    usePendingPageWork.setState({ hasUnsentReply });
    const unsubscribe = useComposerStore.subscribe((next, previous) => {
      if (next.personEpoch === previous.personEpoch) return;
      store.getState().clearAll();
      forgetPerson();
    });
    return () => {
      unsubscribe();
      if (usePendingPageWork.getState().hasUnsentReply === hasUnsentReply)
        usePendingPageWork.setState({ hasUnsentReply: undefined });
    };
  }, [denied, enabled, forgetPerson, store]);
  // Leaving the target destroys the whole frame. Report only the existing
  // page-work flag to the entry; navigation inside the frame keeps the draft.
  useLayoutEffect(() => {
    if (!embedded || !enabled || denied) return;
    let release: (() => void) | undefined;
    const sync = () => {
      if (hasUnsentReplyDraft(store.getState().entries)) release ??= beginPendingPageWork();
      else {
        release?.();
        release = undefined;
      }
    };
    sync();
    const unsubscribe = store.subscribe(sync);
    return () => {
      unsubscribe();
      release?.();
    };
  }, [denied, embedded, enabled, store]);
  useEffect(() => {
    if (enabled && !denied) store.getState().retainGroups(JSON.parse(key) as string[]);
    else store.getState().clearAll();
  }, [denied, enabled, key, store]);
  useEffect(() => () => store.getState().clearAll(), [store]);
  return (
    <PendingReplyStoreContext.Provider value={enabled && !denied ? store : null}>
      <PendingSummaryContext.Provider value={enabled && !denied ? value : null}>
        {children}
      </PendingSummaryContext.Provider>
    </PendingReplyStoreContext.Provider>
  );
}
