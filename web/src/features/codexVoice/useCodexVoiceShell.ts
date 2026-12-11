import { useEffect, useMemo, useRef, useState } from "react";
import { useGroupStore, useUIStore } from "../../stores";
import type { ChetGroupContext } from "../../services/api/chet";
import { useChetConversation } from "../chet/useChetConversation";
import { useCodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { useCodexVoiceAnalystSettings } from "./useCodexVoiceAnalystSettings";
import { usePublishVoiceCallTarget } from "./useVoiceCallTargetMarks";

export function useCodexVoiceShell(
  enabled: boolean,
  options: { openMessage?: (groupId: string, eventId: string) => void } = {},
) {
  const [openPanel, setOpenPanel] = useState<"chet" | "call" | null>(null);
  const detailsOpen = enabled && openPanel === "chet";
  const callPanelOpen = enabled && openPanel === "call";
  const [analystSettingsActive, setAnalystSettingsActive] = useState(false);
  const controller = useCodexVoiceSessionController(enabled);
  const { call, owned: controllerOwned, phase } = controller;
  // The owning page reaches a media phase locally. The host's connected flag comes from
  // the status read on other pages; the target in both cases is the host's call target.
  const mediaConnected =
    controllerOwned && ["listening", "responding", "speaking", "analysing"].includes(phase);
  const confirmedTarget =
    enabled && (call?.connected || mediaConnected) ? (call?.target ?? null) : null;
  usePublishVoiceCallTarget(confirmedTarget);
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

  useEffect(() => {
    if (!enabled) setOpenPanel(null);
  }, [enabled]);
  // A call's results open in the Group each message was recorded in, never in whichever Group
  // is shown, and only on the page that holds the call: another tab's call has no results here.
  // This page's last call keeps its results until the next start, as its call panel shows them.
  const openMessage = options.openMessage;
  const lastCallHere = !controller.isEngaged && controller.callLog.length > 0;
  const openCallMessage = useMemo(
    () => (openMessage && (controllerOwned || lastCallHere) ? openMessage : undefined),
    [controllerOwned, lastCallHere, openMessage],
  );
  return {
    controller,
    analystSettings,
    setAnalystSettingsActive,
    chet,
    detailsOpen,
    openDetails: () => setOpenPanel("chet"),
    closeDetails: () => setOpenPanel((current) => (current === "chet" ? null : current)),
    callPanelOpen,
    openCallPanel: () => setOpenPanel("call"),
    closeCallPanel: () => setOpenPanel((current) => (current === "call" ? null : current)),
    openSourceMessage: openMessage,
    openCallMessage,
  };
}
export type CodexVoiceShellState = ReturnType<typeof useCodexVoiceShell>;
