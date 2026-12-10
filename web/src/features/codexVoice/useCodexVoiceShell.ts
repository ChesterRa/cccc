import { useEffect, useMemo, useRef, useState } from "react";
import { useGroupStore, useUIStore } from "../../stores";
import type { ChetGroupContext } from "../../services/api/chet";
import { useChetConversation } from "../chet/useChetConversation";
import { useCodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { useCodexVoiceAnalystSettings } from "./useCodexVoiceAnalystSettings";

export function useCodexVoiceShell(
  enabled: boolean,
  options: { openMessage?: (groupId: string, eventId: string) => void } = {},
) {
  const [detailsOpen, setDetailsOpen] = useState(false);
  // The phone's voice list sheet, opened from the header key or the call bar.
  const [targetsOpen, setTargetsOpen] = useState(false);
  const [analystSettingsActive, setAnalystSettingsActive] = useState(false);
  const controller = useCodexVoiceSessionController(enabled);
  const analystSettings = useCodexVoiceAnalystSettings(
    enabled && analystSettingsActive,
    controller,
  );
  const selectedGroupId = useGroupStore((state) => state.selectedGroupId);
  const groupDoc = useGroupStore((state) => state.groupDoc);
  const groups = useGroupStore((state) => state.groups);
  // The open group, as a label Chet carries with a message; it grants nothing.
  const currentContext = useMemo<ChetGroupContext | null>(() => {
    const groupId = String(selectedGroupId || "").trim();
    if (!groupId) return null;
    const doc = groupDoc?.group_id === groupId ? groupDoc : null;
    const title =
      doc?.title?.trim() ||
      groups.find((group) => group.group_id === groupId)?.title?.trim() ||
      groupId;
    return { group_id: groupId, group_title: title, scope_key: doc?.active_scope_key || null };
  }, [groupDoc, groups, selectedGroupId]);
  // Only a confirmed administrator's page reads Chet's history in the background; any other
  // page would be refused each time.
  const isWebAdmin = useUIStore((state) => state.isWebAdmin);
  const chet = useChetConversation({
    enabled,
    open: detailsOpen,
    followClosed: isWebAdmin === true,
    currentContext,
    // The first send can start the shared Analyst; read it so its status shows.
    onRegistered: () => void controller.refresh(false),
  });
  // When Chet is started or stopped in the background (e.g., unattended mode), notice on each
  // confirmed `/api/v1/chet/status` tick without adding a new poll timer. Transient refresh
  // failures leave `controller.analyst?.generation` mismatched so the next status tick retries.
  const syncRefreshInFlightRef = useRef(false);
  const chetStatus = chet.status;
  const chetStatusSeq = chet.appliedStatusSeq;
  const controllerOwned = controller.owned;
  const analystGeneration = controller.analyst?.generation ?? null;
  const refreshController = controller.refresh;
  // This page's call with no Chet attached (it started with a member) takes Chet's own snapshot on
  // the same status reads, so a Chet that starts later, or new approvals, reach its console. A
  // call Chet is attached to gets Chet over its own socket instead.
  const callAnalystGeneration = controller.call?.analyst_generation ?? null;
  const syncUnboundAnalyst = controller.syncUnboundAnalyst;
  const pageAnalystGeneration = analystGeneration;
  useEffect(() => {
    if (!enabled || !controllerOwned || callAnalystGeneration || !chetStatus) return;
    // With no Chet on either side there is nothing to read.
    if (!chetStatus.generation && !pageAnalystGeneration) return;
    if (syncRefreshInFlightRef.current) return;
    syncRefreshInFlightRef.current = true;
    void Promise.resolve(syncUnboundAnalyst()).finally(() => {
      syncRefreshInFlightRef.current = false;
    });
  }, [
    callAnalystGeneration,
    chetStatus,
    chetStatusSeq,
    controllerOwned,
    enabled,
    pageAnalystGeneration,
    syncUnboundAnalyst,
  ]);
  useEffect(() => {
    if (!enabled || controllerOwned || !chetStatus || syncRefreshInFlightRef.current) return;
    const reportedGeneration = chetStatus.generation;
    if (reportedGeneration === analystGeneration) return;
    if (reportedGeneration === null && chetStatus.owner_busy) return;
    syncRefreshInFlightRef.current = true;
    void Promise.resolve(refreshController(false)).finally(() => {
      syncRefreshInFlightRef.current = false;
    });
  }, [analystGeneration, chetStatus, chetStatusSeq, controllerOwned, enabled, refreshController]);

  // The phone sheet closes when choosing stops being possible (a start, stop or switch began, or
  // another tab took the call), so a list left open cannot act on a call in flight.
  const canChooseTarget = controller.canChooseTarget;
  useEffect(() => {
    if (!canChooseTarget || !enabled) setTargetsOpen(false);
  }, [canChooseTarget, enabled]);
  // A call's results open in the Group each message was recorded in, never in whichever Group
  // is shown, and only on the page that holds the call: another tab's call has no results here.
  const openMessage = options.openMessage;
  const openCallMessage = useMemo(
    () => (openMessage && controllerOwned ? openMessage : undefined),
    [controllerOwned, openMessage],
  );
  return {
    controller,
    analystSettings,
    setAnalystSettingsActive,
    chet,
    detailsOpen,
    start: () => {
      if (!controller.isEngaged) void controller.start();
    },
    openDetails: () => setDetailsOpen(true),
    closeDetails: () => setDetailsOpen(false),
    // Voice may stop being allowed while the sheet is open (a permission change); it then closes.
    targetsOpen: targetsOpen && enabled,
    setTargetsOpen,
    openTargets: () => setTargetsOpen(true),
    openCallMessage,
  };
}
export type CodexVoiceShellState = ReturnType<typeof useCodexVoiceShell>;
