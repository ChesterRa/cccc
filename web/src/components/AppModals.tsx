import { requestWorkspaceNavigation } from "../stores/workspaceNavigation";
import { useGroupResourcePanel, useResourcePanelStore } from "../stores/useResourcePanelStore";
// AppModals renders all modal components in one place.
import { Suspense, useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { ErrorBoundary } from "./ErrorBoundary";
import { LazyModalFallback } from "./LazyModalFallback";
import { WindowNotLoaded } from "./PartNotLoaded";
import { lazyPart } from "../utils/lazyPart";
import { MobileMenuSheet } from "./layout/MobileMenuSheet";
import { CreateGroupModal } from "./modals/CreateGroupModal";
import { useCreateGroupDirectoryBrowser } from "./modals/useCreateGroupDirectoryBrowser";
import { ActorConfigModal } from "./modals/ActorConfigModal";
import { useAppModalActorActions } from "./modals/useAppModalActorActions";
import { GroupEditModal } from "./modals/GroupEditModal";
import { InboxModal } from "./modals/InboxModal";
import { PresentationPinModal } from "./presentation/PresentationPinModal";
import { RelayMessageModal } from "./modals/RelayMessageModal";
import { RecipientsModal, type RecipientError } from "./modals/RecipientsModal";
import {
  openContextModalData,
  syncContextModalData,
  type ContextModalFetch,
} from "../features/contextModal/contextRead";
import { findPresentationSlot } from "../utils/presentation";
import { buildPresentationRefForSlot } from "../utils/presentationRefs";
import { formatGroupSettingsUpdateError } from "../utils/groupSettingsErrors";
import { formatDaemonError } from "../utils/daemonErrorText";
import { forwardedMessageText } from "../utils/messagePerspective";
import { installedRuntimeFor } from "../utils/installedRuntime";
import { actorGenerationIdentity, sameActorConfiguration } from "../utils/actorIdentity";
import { projectCrossGroupRecipients, projectMessageMode } from "../utils/crossGroupRecipients";
import { CHET_NAME, CHET_PRINCIPAL } from "../utils/chetIdentity";
import { currentErrorDetail, currentRecipientErrors } from "../utils/currentReplyErrors";
import { constraintEntries } from "../features/constraints/entries";
import { hasPendingActorSwitch } from "../features/runtimeSwitch/runtimeSwitchState";
import { keepLiveReceipts } from "../utils/mergeLedgerEvents";
import {
  useGroupStore,
  useObservabilityStore,
  useUIStore,
  useModalStore,
  useComposerStore,
  useInboxStore,
  useFormStore,
  selectChatBucketState,
} from "../stores";
import { getRecipientActorIdsForEvent } from "../hooks/useSSE";
import { useActorDisplayNameMap } from "../hooks/useActorDisplayName";
import { buildToLabel } from "./messageBubble/model";
import * as api from "../services/api";
import { fetchLocalSessionRecovery } from "../services/api/localSessions";
import {
  type Actor,
  RUNTIME_INFO,
  LedgerEvent,
  LedgerEventStatusPayload,
  GroupSettings,
  ChatMessageData,
  type MessageAttachment,
  PresentationMessageRef,
  type SupportedRuntime,
  TextScale,
  Theme,
} from "../types";
import { useShallow } from "zustand/react/shallow";

const ContextModal = lazyPart(
  () => import("./ContextModal/index").then((module) => ({ default: module.ContextModal })),
  WindowNotLoaded,
);
const SettingsModal = lazyPart(
  () => import("./SettingsModal").then((module) => ({ default: module.SettingsModal })),
  WindowNotLoaded,
);
const PresentationViewerModal = lazyPart(
  () =>
    import("./presentation/PresentationViewerModal").then((module) => ({
      default: module.PresentationViewerModal,
    })),
  WindowNotLoaded,
);
const CapabilityCenterWorkspace = lazyPart(
  () =>
    import("./capabilities/CapabilityCenterWorkspace").then((module) => ({
      default: module.CapabilityCenterWorkspace,
    })),
  WindowNotLoaded,
);

const NO_ACTORS: Actor[] = [];

interface AppModalsProps {
  codexVoice: import("../features/codexVoice/useCodexVoiceShell").CodexVoiceShellState;
  /** The app header shows the realtime voice key, so narrow phones list Presentation in ⋮. */
  voiceHeaderKey?: boolean;
  isDark: boolean;
  theme: Theme;
  textScale: TextScale;
  readOnly?: boolean;
  notificationsAllowed?: boolean;
  ccccHome: string;
  composerRef: React.RefObject<HTMLTextAreaElement | null>;
  onStartReply: (ev: LedgerEvent) => void;
  onThemeChange: (theme: Theme) => void;
  onTextScaleChange: (scale: TextScale) => void;
  onDeleteGroup: (groupId: string, afterConfirm?: () => void) => Promise<void>;
  fetchContext: ContextModalFetch;
  canManageGroups: boolean;
  /** This viewer may read the CCCC host: a confirmed administrator of the private Web. */
  hostStatusAllowed?: boolean;
  accountLabel?: string | null;
  onSelectGroup?: (groupId: string) => void;
  onOpenMember?: (groupId: string, actorId: string) => void;
  onNativeActorCreated?: (
    visit: import("../hooks/useAppTabState").CreatedNativeActorNavigation,
  ) => void;
}

function sortPresentationSlotIds(slotIds: string[]): string[] {
  return [...slotIds].sort((left, right) => {
    const leftIndex = Number(String(left || "").replace("slot-", "")) || 0;
    const rightIndex = Number(String(right || "").replace("slot-", "")) || 0;
    return leftIndex - rightIndex;
  });
}

function findChatMessageInLists(
  lists: ReadonlyArray<LedgerEvent[] | undefined>,
  eventId: string,
): LedgerEvent | null {
  if (!eventId) return null;
  for (const list of lists) {
    const hit = list?.find((x) => x.kind === "chat.message" && String(x.id || "") === eventId);
    if (hit) return hit;
  }
  return null;
}

export function AppModals({
  codexVoice,
  voiceHeaderKey = false,
  isDark,
  theme,
  textScale,
  readOnly,
  notificationsAllowed,
  ccccHome,
  composerRef,
  onStartReply,
  onThemeChange,
  onTextScaleChange,
  onDeleteGroup,
  onNativeActorCreated,
  fetchContext,
  canManageGroups,
  hostStatusAllowed = false,
  accountLabel,
  onSelectGroup,
  onOpenMember,
}: AppModalsProps) {
  const { t } = useTranslation(["actors", "chat", "modals"]);
  // Stores
  const {
    groups,
    selectedGroupId,
    groupDoc,
    events,
    chatWindow,
    senderHistoryEvents,
    actors,
    groupContext,
    groupSettings,
    groupPresentation,
    runtimes,
    runtimeDetectionStatus,
    setSelectedGroupId,
    setGroupContext,
    setGroupSettings,
    setGroupPresentation,
    refreshGroups,
    refreshSettings,
    refreshActors,
    loadGroup,
    openChatWindow,
    mergeEventStatuses,
  } = useGroupStore(
    useShallow((s) => {
      const bucket = selectChatBucketState(s, s.selectedGroupId);
      return {
        groups: s.groups,
        selectedGroupId: s.selectedGroupId,
        groupDoc: s.groupDoc,
        events: bucket.events,
        chatWindow: bucket.chatWindow,
        senderHistoryEvents: bucket.senderHistory?.events,
        actors: s.actors,
        groupContext: s.groupContext,
        groupSettings: s.groupSettings,
        groupPresentation: s.groupPresentation,
        runtimes: s.runtimes,
        runtimeDetectionStatus: s.runtimeDetectionStatus,
        setSelectedGroupId: s.setSelectedGroupId,
        setGroupContext: s.setGroupContext,
        setGroupSettings: s.setGroupSettings,
        setGroupPresentation: s.setGroupPresentation,
        refreshGroups: s.refreshGroups,
        refreshSettings: s.refreshSettings,
        refreshActors: s.refreshActors,
        loadGroup: s.loadGroup,
        openChatWindow: s.openChatWindow,
        mergeEventStatuses: s.mergeEventStatuses,
      };
    }),
  );

  const {
    busy,
    isSmallScreen,
    setBusy,
    showError,
    showNotice,
    setActiveTab,
    setChatMobileSurface,
    setGroupWorkView,
  } = useUIStore(
    useShallow((s) => ({
      busy: s.busy,
      isSmallScreen: s.isSmallScreen,
      setBusy: s.setBusy,
      showError: s.showError,
      showNotice: s.showNotice,
      setActiveTab: s.setActiveTab,
      setChatMobileSurface: s.setChatMobileSurface,
      setGroupWorkView: s.setGroupWorkView,
    })),
  );
  const resourcePanel = useGroupResourcePanel(selectedGroupId);
  const lastClosedResources = resourcePanel.closed[0];

  const {
    modals,
    recipientsEventId: _recipientsEventId,
    relayEventId,
    relaySource,
    presentationViewer,
    presentationPin,
    editingActor,
    openModal,
    closeModal,
    setRecipientsModal,
    setRelayModal,
    setPresentationViewer,
    setPresentationPin,
    clearPresentationSlotAttention,
    setEditingActor,
    clearContextTask,
  } = useModalStore(
    useShallow((s) => ({
      modals: s.modals,
      recipientsEventId: s.recipientsEventId,
      relayEventId: s.relayEventId,
      relaySource: s.relaySource,
      presentationViewer: s.presentationViewer,
      presentationPin: s.presentationPin,
      editingActor: s.editingActor,
      openModal: s.openModal,
      closeModal: s.closeModal,
      setRecipientsModal: s.setRecipientsModal,
      setRelayModal: s.setRelayModal,
      setPresentationViewer: s.setPresentationViewer,
      setPresentationPin: s.setPresentationPin,
      clearPresentationSlotAttention: s.clearPresentationSlotAttention,
      setEditingActor: s.setEditingActor,
      clearContextTask: s.clearContextTask,
    })),
  );
  const editingActorSection = useModalStore((state) => state.editingActorSection);
  const presentationAttention = useModalStore((state) => state.presentationAttention);
  const existingSessionsGroupId = useModalStore((state) => state.existingSessionsGroupId);
  const openSettingsTarget = useModalStore((state) => state.openSettingsTarget);
  const contextTaskId = useModalStore((state) => state.contextTaskId);
  const contextPlace = useModalStore((state) => state.contextPlace);
  const capabilityCenterGroupId = useModalStore((state) => state.capabilityCenterGroupId);
  const setCapabilityCenter = useModalStore((state) => state.setCapabilityCenter);
  // The capability center acts on the Group it opened for; another Group closes it.
  useEffect(() => {
    if (
      capabilityCenterGroupId !== null &&
      capabilityCenterGroupId !== String(selectedGroupId || "").trim()
    ) {
      setCapabilityCenter(null);
    }
  }, [capabilityCenterGroupId, selectedGroupId, setCapabilityCenter]);

  const { inboxTarget, inboxMessages, setInboxMessages, clearInbox } = useInboxStore(
    useShallow((s) => ({
      inboxTarget: s.inboxTarget,
      inboxMessages: s.inboxMessages,
      setInboxMessages: s.setInboxMessages,
      clearInbox: s.clearInbox,
    })),
  );
  useEffect(() => {
    if (inboxTarget && inboxTarget.groupId !== selectedGroupId) {
      clearInbox();
      closeModal("inbox");
    }
  }, [inboxTarget, selectedGroupId, clearInbox, closeModal]);
  const setQuotedPresentationRef = useComposerStore((state) => state.setQuotedPresentationRef);
  const setComposerDestGroupId = useComposerStore((state) => state.setDestGroupId);
  const [messageActionBusy, setMessageActionBusy] = useState("");

  const {
    editGroupTitle,
    editGroupTopic,
    setEditGroupTitle,
    setEditGroupTopic,
    editActorRuntime,
    editActorCommand,
    editActorTitle,
    editActorNotes,
    editActorCapabilityAutoloadText,
    setEditActorRuntime,
    setEditActorCommand,
    setEditActorTitle,
    setEditActorNotes,
    setEditActorCapabilityAutoloadText,
    newActorId,
    newActorRole,
    newActorRuntime,
    newActorCommand,
    newActorUseDefaultCommand,
    newActorSecretsSetText,
    newActorCapabilityAutoloadText,
    newActorNotes,
    newActorUseProfile,
    newActorProfileId,
    addActorError,
    setNewActorId,
    setNewActorRole,
    setNewActorRuntime,
    setNewActorCommand,
    setNewActorUseDefaultCommand,
    setNewActorSecretsSetText,
    setNewActorCapabilityAutoloadText,
    setNewActorNotes,
    setNewActorUseProfile,
    setNewActorProfileId,
    setAddActorError,
    resetAddActorForm,
    createGroupPath,
    createGroupName,
    dirItems,
    dirSuggestions,
    currentDir,
    parentDir,
    showDirBrowser,
    setCreateGroupPath,
    setCreateGroupName,
    resetCreateGroupForm,
  } = useFormStore(
    useShallow((s) => ({
      editGroupTitle: s.editGroupTitle,
      editGroupTopic: s.editGroupTopic,
      setEditGroupTitle: s.setEditGroupTitle,
      setEditGroupTopic: s.setEditGroupTopic,
      editActorRuntime: s.editActorRuntime,
      editActorCommand: s.editActorCommand,
      editActorTitle: s.editActorTitle,
      editActorNotes: s.editActorNotes,
      editActorCapabilityAutoloadText: s.editActorCapabilityAutoloadText,
      setEditActorRuntime: s.setEditActorRuntime,
      setEditActorCommand: s.setEditActorCommand,
      setEditActorTitle: s.setEditActorTitle,
      setEditActorNotes: s.setEditActorNotes,
      setEditActorCapabilityAutoloadText: s.setEditActorCapabilityAutoloadText,
      newActorId: s.newActorId,
      newActorRole: s.newActorRole,
      newActorRuntime: s.newActorRuntime,
      newActorCommand: s.newActorCommand,
      newActorUseDefaultCommand: s.newActorUseDefaultCommand,
      newActorSecretsSetText: s.newActorSecretsSetText,
      newActorCapabilityAutoloadText: s.newActorCapabilityAutoloadText,
      newActorNotes: s.newActorNotes,
      newActorUseProfile: s.newActorUseProfile,
      newActorProfileId: s.newActorProfileId,
      addActorError: s.addActorError,
      setNewActorId: s.setNewActorId,
      setNewActorRole: s.setNewActorRole,
      setNewActorRuntime: s.setNewActorRuntime,
      setNewActorCommand: s.setNewActorCommand,
      setNewActorUseDefaultCommand: s.setNewActorUseDefaultCommand,
      setNewActorSecretsSetText: s.setNewActorSecretsSetText,
      setNewActorCapabilityAutoloadText: s.setNewActorCapabilityAutoloadText,
      setNewActorNotes: s.setNewActorNotes,
      setNewActorUseProfile: s.setNewActorUseProfile,
      setNewActorProfileId: s.setNewActorProfileId,
      setAddActorError: s.setAddActorError,
      resetAddActorForm: s.resetAddActorForm,
      createGroupPath: s.createGroupPath,
      createGroupName: s.createGroupName,
      dirItems: s.dirItems,
      dirSuggestions: s.dirSuggestions,
      currentDir: s.currentDir,
      parentDir: s.parentDir,
      showDirBrowser: s.showDirBrowser,
      setCreateGroupPath: s.setCreateGroupPath,
      setCreateGroupName: s.setCreateGroupName,
      resetCreateGroupForm: s.resetCreateGroupForm,
    })),
  );

  const directoryBrowser = useCreateGroupDirectoryBrowser();
  const handleActorScopeAttached = useCallback(
    (groupId: string, scope: api.AttachScopeResult["scope"]) => {
      useGroupStore.setState((state) => {
        const doc = state.groupDoc;
        if (state.selectedGroupId !== groupId || doc?.group_id !== groupId) return state;
        const scopes = doc.scopes || [];
        return {
          groupDoc: {
            ...doc,
            scopes: scopes.some((item) => item.scope_key === scope.scope_key)
              ? scopes.map((item) => (item.scope_key === scope.scope_key ? scope : item))
              : [...scopes, scope],
          },
        };
      });
    },
    [],
  );
  const [presentationViewerCacheByGroup, setPresentationViewerCacheByGroup] = useState<
    Record<string, string[]>
  >({});
  const {
    actorProfiles,
    actorProfilesBusy,
    editActorNotesBusy,
    editActorNotesError,
    savedActorNotes,
    retryEditActorNotes,
    loadActorProfiles,
    handleSaveEditActorOnly,
    handleSaveEditActorAndRestart,
    handleSaveEditActorBasics,
    handleSetEditActorForeman,
    handleSaveEditActorAsProfile,
    handleAddActor,
    handleSaveNewActorAsProfile,
    suggestedActorId,
    canAddActor,
    addActorDisabledReason,
    handleCloseAddActor,
    handleCancelEditActor,
  } = useAppModalActorActions({
    selectedGroupId,
    actors,
    runtimes,
    runtimeDetectionStatus,
    busy,
    setBusy,
    showError,
    showNotice,
    addActorModalOpen: modals.addActor,
    editingActor,
    setEditingActor,
    closeModal,
    refreshActors,
    onNativeActorCreated,
    editActorRuntime,
    editActorCommand,
    editActorTitle,
    editActorNotes,
    editActorCapabilityAutoloadText,
    setEditActorNotes,
    newActorId,
    newActorRole,
    newActorRuntime,
    newActorCommand,
    newActorUseDefaultCommand,
    newActorSecretsSetText,
    newActorCapabilityAutoloadText,
    newActorNotes,
    newActorUseProfile,
    newActorProfileId,
    setAddActorError,
    resetAddActorForm,
    t,
  });

  // The form opens on Codex. When Codex is not installed but another command-line runtime is, as
  // for someone with only Claude Code, show that one instead of a disabled Add. Detection can finish
  // after the reader has started, so leave the runtime alone once they have picked one themselves
  // (the same one included), or while they use their own command or a Runtime Profile.
  const newActorRuntimePickedRef = useRef(false);
  useEffect(() => {
    if (modals.addActor) newActorRuntimePickedRef.current = false;
  }, [modals.addActor]);
  useEffect(() => {
    if (!modals.addActor || runtimeDetectionStatus !== "ready") return;
    if (newActorRuntimePickedRef.current || !newActorUseDefaultCommand || newActorUseProfile)
      return;
    const installed = installedRuntimeFor(newActorRuntime, runtimes);
    if (!installed || installed === newActorRuntime) return;
    // As when the reader switches: a command typed for the old runtime must not come back with it.
    setNewActorRuntime(installed);
    setNewActorCommand(
      String(runtimes.find((item) => item.name === installed)?.recommended_command || "").trim(),
    );
  }, [
    modals.addActor,
    newActorRuntime,
    newActorUseDefaultCommand,
    newActorUseProfile,
    runtimeDetectionStatus,
    runtimes,
    setNewActorCommand,
    setNewActorRuntime,
  ]);
  const pickNewActorRuntime = useCallback(
    (runtime: SupportedRuntime) => {
      newActorRuntimePickedRef.current = true;
      setNewActorRuntime(runtime);
    },
    [setNewActorRuntime],
  );

  const rememberPresentationViewerSlot = useCallback((groupId: string, slotId: string) => {
    const normalizedGroupId = String(groupId || "").trim();
    const normalizedSlotId = String(slotId || "").trim();
    if (!normalizedGroupId || !normalizedSlotId) return;
    setPresentationViewerCacheByGroup((current) => {
      const existing = current[normalizedGroupId] || [];
      if (existing.includes(normalizedSlotId)) return current;
      return {
        ...current,
        [normalizedGroupId]: sortPresentationSlotIds([...existing, normalizedSlotId]),
      };
    });
  }, []);

  const forgetPresentationViewerSlot = useCallback((groupId: string, slotId: string) => {
    const normalizedGroupId = String(groupId || "").trim();
    const normalizedSlotId = String(slotId || "").trim();
    if (!normalizedGroupId || !normalizedSlotId) return;
    setPresentationViewerCacheByGroup((current) => {
      const existing = current[normalizedGroupId] || [];
      if (!existing.includes(normalizedSlotId)) return current;
      const nextSlots = existing.filter((item) => item !== normalizedSlotId);
      if (nextSlots.length === existing.length) return current;
      if (nextSlots.length === 0) {
        const next = { ...current };
        delete next[normalizedGroupId];
        return next;
      }
      return { ...current, [normalizedGroupId]: nextSlots };
    });
  }, []);

  useEffect(() => {
    if (presentationViewer && presentationViewer.groupId !== selectedGroupId) {
      setPresentationViewer(null);
    }
  }, [presentationViewer, selectedGroupId, setPresentationViewer]);

  useEffect(() => {
    if (!presentationViewer) return;
    if (presentationViewer.groupId !== selectedGroupId) return;
    if (findPresentationSlot(groupPresentation, presentationViewer.slotId)?.card) return;
    if (presentationViewer.focusRef) return;
    setPresentationViewer(null);
  }, [groupPresentation, presentationViewer, selectedGroupId, setPresentationViewer]);

  useEffect(() => {
    if (!presentationViewer) return;
    rememberPresentationViewerSlot(presentationViewer.groupId, presentationViewer.slotId);
  }, [presentationViewer, rememberPresentationViewerSlot]);

  useEffect(() => {
    if (presentationPin && presentationPin.groupId !== selectedGroupId) {
      setPresentationPin(null);
    }
  }, [presentationPin, selectedGroupId, setPresentationPin]);

  const presentationViewerSlotIds = useMemo(() => {
    const gid = String(selectedGroupId || "").trim();
    if (!gid) return [];
    const cachedSlots = (presentationViewerCacheByGroup[gid] || []).filter(
      (slotId) => !!findPresentationSlot(groupPresentation, slotId)?.card,
    );
    const activeSlotId =
      presentationViewer && presentationViewer.groupId === gid
        ? String(presentationViewer.slotId || "").trim()
        : "";
    if (activeSlotId && !cachedSlots.includes(activeSlotId)) {
      cachedSlots.push(activeSlotId);
    }
    return sortPresentationSlotIds(cachedSlots);
  }, [groupPresentation, presentationViewer, presentationViewerCacheByGroup, selectedGroupId]);

  // Computed
  const selectedGroupRunning = useGroupStore((s) => {
    const group = s.groups.find((g) => String(g.group_id || "") === s.selectedGroupId);
    return group?.runtime_status?.available === false ? null : (group?.running ?? false);
  });
  const hasForeman = actors.some((a) => a.role === "foreman");
  // The editor keeps its draft while the member list refreshes, so the Group role comes
  // from the current list and not from the copy taken when the editor opened. A member
  // removed and added again under the same ID is someone else: no role change for it here.
  const editingGeneration = editingActor ? actorGenerationIdentity(editingActor) : undefined;
  const editingRosterActor = editingGeneration
    ? actors.find(
        (actor) =>
          actor.id === editingActor?.id && actorGenerationIdentity(actor) === editingGeneration,
      )
    : undefined;
  // Every listed member, disabled ones included, must be seen stopped; the daemon checks
  // again, internal members included.
  const membersSeenStopped = actors.length > 0 && actors.every((a) => a.running === false);

  // Recipients read as the message head's To line reads: members by name, the user as the
  // message head names them.
  const actorDisplayNames = useActorDisplayNameMap(actors);
  const userRecipientLabel = readOnly ? t("chat:senderUser") : t("chat:messageAuthorYou");

  // Compute messageMeta for RecipientsModal (moved from App.tsx)
  const messageMetaEvent = useMemo(() => {
    if (!_recipientsEventId) return null;
    return findChatMessageInLists(
      [events, chatWindow?.events, senderHistoryEvents],
      _recipientsEventId,
    );
  }, [chatWindow?.events, events, senderHistoryEvents, _recipientsEventId]);

  const messageMeta = useMemo(() => {
    if (!messageMetaEvent) return null;
    // Type guard: ensure data.to is an array.
    const metaData = messageMetaEvent.data as ChatMessageData | undefined;
    const dstGroupId = String(metaData?.dst_group_id || "").trim();
    const toTokensList = dstGroupId
      ? projectCrossGroupRecipients(metaData)
      : (Array.isArray(metaData?.to) ? metaData.to : [])
          .map((x) => String(x || "").trim())
          .filter((s) => s.length > 0);
    const toLabel = buildToLabel({
      hasDestination: !!dstGroupId,
      dstGroupId,
      dstTo: toTokensList,
      groupLabelById: {},
      // An old record without recipients lists the whole Group below, so it reads as @all.
      recipients: toTokensList.length > 0 ? toTokensList : ["@all"],
      displayNameMap: actorDisplayNames,
      userLabel: userRecipientLabel,
    });
    const messageMode = projectMessageMode(metaData) || "send";
    const rs =
      messageMetaEvent._read_status && typeof messageMetaEvent._read_status === "object"
        ? messageMetaEvent._read_status
        : null;

    const os =
      messageMetaEvent._obligation_status && typeof messageMetaEvent._obligation_status === "object"
        ? messageMetaEvent._obligation_status
        : null;
    if (metaData?.dst_instance_id) {
      const delivery = messageMetaEvent._connect_delivery || { state: "queued" as const };
      const titles = metaData.dst_actor_titles || {};
      return {
        sourceEventId: String(messageMetaEvent.id || ""),
        toLabel: toTokensList.map((id) => titles[id] || id).join(", "),
        entries: toTokensList.map((id) => ({
          id,
          label: titles[id] || id,
          cleared:
            messageMode === "request_reply"
              ? !!os?.[id]?.replied || !!os?.[id]?.cancelled
              : delivery.state === "sent",
          deliveryState: "",
          read: false,
          replied: !!os?.[id]?.replied,
          replyRequested: messageMode === "request_reply",
          cancelled: !!os?.[id]?.cancelled,
        })),
        statusKind: messageMode === "request_reply" ? ("reply" as const) : ("delivery" as const),
        messageMode,
        remoteDelivery: delivery,
        canCancelReply:
          messageMode === "request_reply" &&
          !messageMetaEvent._connect_cancellation &&
          toTokensList.some((id) => !os?.[id]?.replied && !os?.[id]?.cancelled),
      };
    }
    if (os) {
      const recipientIds = Object.keys(os);
      const recipientIdSet = new Set(recipientIds);
      const entries = [
        ...actors
          .map((a) => String(a.id || ""))
          .filter((id) => id && recipientIdSet.has(id))
          .map((id) => {
            const deliveryState = String(os[id]?.delivery_state || "");
            return {
              id,
              label: actorDisplayNames.get(id),
              cleared:
                messageMode === "mail"
                  ? !!rs?.[id]
                  : messageMode === "request_reply"
                    ? !!os[id]?.replied || !!os[id]?.cancelled
                    : ["accepted", "ambiguous"].includes(deliveryState),
              deliveryState,
              deliveryReason: String(os[id]?.delivery_reason || ""),
              deliveryReasonCode: String(os[id]?.delivery_reason_code || "") || undefined,
              deliveryEvidence: String(os[id]?.delivery_evidence || "") || undefined,
              waitingReason: String(os[id]?.waiting_reason || "") || undefined,
              read: !!rs?.[id],
              replied: !!os[id]?.replied,
              replyRequested: !!os[id]?.reply_requested,
              cancelled: !!os[id]?.cancelled,
            };
          }),
        recipientIdSet.has("user")
          ? {
              id: "user",
              label: userRecipientLabel,
              cleared:
                messageMode === "mail"
                  ? !!rs?.user
                  : messageMode === "request_reply"
                    ? !!os.user?.replied || !!os.user?.cancelled
                    : ["accepted", "ambiguous"].includes(String(os.user?.delivery_state || "")),
              deliveryState: String(os["user"]?.delivery_state || ""),
              read: !!rs?.user,
              replied: !!os["user"]?.replied,
              replyRequested: !!os["user"]?.reply_requested,
              cancelled: !!os["user"]?.cancelled,
            }
          : null,
        // Chet takes a message in its own panel, which this Group's ledger does not
        // record, so only a request's reply or cancellation is shown for it.
        os[CHET_PRINCIPAL]?.reply_requested
          ? {
              id: CHET_PRINCIPAL,
              label: CHET_NAME,
              cleared: !!os[CHET_PRINCIPAL]?.replied || !!os[CHET_PRINCIPAL]?.cancelled,
              deliveryState: "",
              read: false,
              replied: !!os[CHET_PRINCIPAL]?.replied,
              replyRequested: true,
              cancelled: !!os[CHET_PRINCIPAL]?.cancelled,
            }
          : null,
      ].filter(Boolean) as Array<{
        id: string;
        label?: string;
        cleared: boolean;
        deliveryState: string;
        deliveryReason?: string;
        deliveryReasonCode?: string;
        deliveryEvidence?: string;
        waitingReason?: string;
        read: boolean;
        replied: boolean;
        replyRequested: boolean;
        cancelled: boolean;
      }>;
      return {
        sourceEventId: String(messageMetaEvent.id || ""),
        toLabel,
        entries,
        statusKind:
          messageMode === "mail"
            ? ("read" as const)
            : messageMode === "request_reply"
              ? ("reply" as const)
              : ("delivery" as const),
        messageMode,
        canCancelReply: recipientIds.some(
          (id) => !!os[id]?.reply_requested && !os[id]?.replied && !os[id]?.cancelled,
        ),
      };
    }

    const recipientIds = rs
      ? Object.keys(rs)
      : getRecipientActorIdsForEvent(messageMetaEvent, actors);
    const recipientIdSet = new Set(recipientIds);
    const entries = actors
      .map((a) => String(a.id || ""))
      .filter((id) => id && recipientIdSet.has(id))
      .map((id) => ({
        id,
        label: actorDisplayNames.get(id),
        cleared: !!(rs && rs[id]),
        deliveryState: "",
        read: !!(rs && rs[id]),
        replied: false,
        replyRequested: false,
        cancelled: false,
      }));

    return {
      sourceEventId: String(messageMetaEvent.id || ""),
      toLabel,
      entries,
      statusKind:
        messageMode === "mail"
          ? ("read" as const)
          : messageMode === "request_reply"
            ? ("reply" as const)
            : ("delivery" as const),
      messageMode,
      canCancelReply: false,
    };
  }, [actorDisplayNames, actors, messageMetaEvent, userRecipientLabel]);

  const settled = useGroupStore(
    (s) => !s.selectedGroupActorsHydrating && !s.selectedGroupActorStatusProvisional,
  );
  // Unattempted Mail has no waiting_reason. Check the current member list:
  // Send now can start a stopped process, but cannot enable a disabled member.
  const disabledMailRecipients =
    settled &&
    messageMeta?.messageMode === "mail" &&
    !(messageMetaEvent?.data as ChatMessageData)?.dst_group_id
      ? new Set(actors.filter((actor) => actor.enabled === false).map((actor) => actor.id))
      : undefined;
  const canSwitch = useUIStore((s) => s.isWebAdmin === true && !s.webReadOnly);
  const showTerminals = useObservabilityStore((s) => s.peerRuntimeVisibility === "visible");
  const currentErrors = useMemo(() => {
    const eventId = messageMetaEvent?.id;
    if (!eventId || readOnly || !settled) return;
    const recipients = currentRecipientErrors(selectedGroupId, messageMetaEvent, actors);
    if (!recipients.length) return;
    const errors = new Map<string, RecipientError>();
    for (const actor of recipients) {
      const { id } = actor;
      const runtime = actor.effective_runtime || actor.runtime || "";
      const open = (edit: boolean) => {
        const group = useGroupStore.getState();
        const ui = useUIStore.getState();
        const modal = useModalStore.getState();
        if (
          ui.webReadOnly ||
          group.selectedGroupId !== selectedGroupId ||
          group.selectedGroupActorsHydrating ||
          group.selectedGroupActorStatusProvisional ||
          modal.recipientsEventId !== eventId
        )
          return;
        const bucket = group.chatByGroup[selectedGroupId];
        const event = findChatMessageInLists(
          [bucket?.events, bucket?.chatWindow?.events, bucket?.senderHistory?.events],
          eventId,
        );
        const member =
          event &&
          currentRecipientErrors(selectedGroupId, event, group.actors).find((a) => a.id === id);
        if (!member || actorGenerationIdentity(member) !== actorGenerationIdentity(actor)) return;
        if (edit) {
          if (
            ui.isWebAdmin !== true ||
            modal.editingActor ||
            hasPendingActorSwitch(group.groupDoc, member, selectedGroupId)
          )
            return;
          modal.setRecipientsModal(null);
          modal.openActorEditor(member);
        } else if (useObservabilityStore.getState().peerRuntimeVisibility === "visible") {
          onOpenMember?.(selectedGroupId, id);
        }
      };
      errors.set(id, {
        runtime: RUNTIME_INFO[runtime]?.label || runtime,
        detail: currentErrorDetail(actor),
        onViewTerminal: showTerminals && onOpenMember ? () => open(false) : undefined,
        onSwitch:
          canSwitch && !editingActor && !hasPendingActorSwitch(groupDoc, actor, selectedGroupId)
            ? () => open(true)
            : undefined,
      });
    }
    return errors;
  }, [
    actors,
    canSwitch,
    editingActor,
    groupDoc,
    messageMetaEvent,
    onOpenMember,
    readOnly,
    selectedGroupId,
    settled,
    showTerminals,
  ]);

  const recipientsStatusRefreshRef = useRef<{ seq: number; controller: AbortController | null }>({
    seq: 0,
    controller: null,
  });

  const cancelMessageStatusRefresh = useCallback(() => {
    recipientsStatusRefreshRef.current.seq += 1;
    recipientsStatusRefreshRef.current.controller?.abort();
    recipientsStatusRefreshRef.current.controller = null;
  }, []);

  const refreshMessageStatus = useCallback(
    async (eventId: string, options?: { groupId?: string; requireOpen?: boolean }) => {
      const targetGroupId = String(options?.groupId ?? selectedGroupId ?? "").trim();
      const targetEventId = String(eventId || "").trim();
      if (!targetGroupId || !targetEventId) return;
      cancelMessageStatusRefresh();
      const seq = recipientsStatusRefreshRef.current.seq;
      const controller = new AbortController();
      recipientsStatusRefreshRef.current.controller = controller;
      const beforeBucket = useGroupStore.getState().chatByGroup[targetGroupId];
      const beforeEvent = findChatMessageInLists(
        [
          beforeBucket?.events,
          beforeBucket?.chatWindow?.events,
          beforeBucket?.senderHistory?.events,
        ],
        targetEventId,
      );
      try {
        const statusResp = await api.fetchLedgerStatuses(targetGroupId, [targetEventId], {
          noCache: true,
          signal: controller.signal,
        });
        if (recipientsStatusRefreshRef.current.seq === seq) {
          recipientsStatusRefreshRef.current.controller = null;
        }
        if (
          !statusResp.ok ||
          controller.signal.aborted ||
          recipientsStatusRefreshRef.current.seq !== seq
        ) {
          return;
        }
        if (
          options?.requireOpen &&
          (useGroupStore.getState().selectedGroupId !== targetGroupId ||
            useModalStore.getState().recipientsEventId !== targetEventId)
        ) {
          return;
        }
        const statuses: Record<string, LedgerEventStatusPayload> | undefined =
          statusResp.result.statuses;
        const rawStatus = statuses?.[targetEventId];
        if (!rawStatus) return;
        const liveBucket = useGroupStore.getState().chatByGroup[targetGroupId];
        const liveEvent = findChatMessageInLists(
          [liveBucket?.events, liveBucket?.chatWindow?.events, liveBucket?.senderHistory?.events],
          targetEventId,
        );
        const nextStatus =
          beforeEvent && liveEvent
            ? keepLiveReceipts(rawStatus, beforeEvent, liveEvent)
            : rawStatus;
        mergeEventStatuses({ [targetEventId]: nextStatus }, targetGroupId);
      } catch {
        if (recipientsStatusRefreshRef.current.seq === seq) {
          recipientsStatusRefreshRef.current.controller = null;
        }
      }
    },
    [cancelMessageStatusRefresh, mergeEventStatuses, selectedGroupId],
  );

  const handleDeliverMessage = useCallback(
    async (actorId: string, forceAmbiguous: boolean) => {
      const targetGroupId = String(selectedGroupId || "").trim();
      const eventId = String(messageMeta?.sourceEventId || "").trim();
      if (!targetGroupId || !eventId || !actorId) return;
      const recipient =
        canManageGroups && !readOnly && !forceAmbiguous && onOpenMember
          ? actors.find((actor) => actor.id === actorId)
          : undefined;
      const sourceId =
        recipient?.external_session_kind === "device" ? recipient.external_session_id : undefined;
      const generation = recipient && actorGenerationIdentity(recipient);
      cancelMessageStatusRefresh();
      setMessageActionBusy(`deliver:${actorId}`);
      try {
        const resp = await api.deliverMessage(targetGroupId, eventId, [actorId], forceAmbiguous);
        if (!resp.ok) {
          if (
            resp.error?.code === "delivery_in_progress" &&
            sourceId &&
            generation &&
            onOpenMember
          ) {
            const stillBound = () => {
              const state = useGroupStore.getState();
              if (
                state.selectedGroupId !== targetGroupId ||
                state.selectedGroupActorStatusProvisional
              ) {
                return false;
              }
              const current = state.actors.find((actor) => actor.id === actorId);
              return (
                current?.external_session_id === sourceId &&
                actorGenerationIdentity(current) === generation
              );
            };
            const actionIsCurrent = () =>
              useModalStore.getState().recipientsEventId === eventId && stillBound();
            if (actionIsCurrent()) {
              const status = await fetchLocalSessionRecovery(targetGroupId, actorId);
              if (
                status.ok &&
                status.result.group_id === targetGroupId &&
                status.result.actor_id === actorId &&
                status.result.source_id === sourceId &&
                status.result.remote === true &&
                status.result.recovery.state === "device_access_ended" &&
                actionIsCurrent()
              ) {
                showNotice({
                  message: t("nativeSession.recovery.states.device_access_ended"),
                  actionLabel: t("settings:update.viewMember"),
                  onAction: () => {
                    if (stillBound()) onOpenMember(targetGroupId, actorId);
                  },
                });
                return;
              }
            }
          }
          if (useGroupStore.getState().selectedGroupId === targetGroupId) {
            const disabled =
              resp.error?.code === "delivery_blocked" &&
              (resp.error.details as { reason?: string } | undefined)?.reason === "actor_disabled";
            showError(
              disabled ? t("modals:recipients.memberDisabled") : formatDaemonError(resp.error),
            );
          }
          return;
        }
        if (
          useGroupStore.getState().selectedGroupId === targetGroupId &&
          useModalStore.getState().recipientsEventId === eventId
        ) {
          await refreshMessageStatus(eventId, { groupId: targetGroupId, requireOpen: true });
        }
      } finally {
        setMessageActionBusy("");
      }
    },
    [
      actors,
      canManageGroups,
      cancelMessageStatusRefresh,
      messageMeta?.sourceEventId,
      onOpenMember,
      readOnly,
      refreshMessageStatus,
      selectedGroupId,
      showError,
      showNotice,
      t,
    ],
  );

  const handleCancelReplyRequest = useCallback(async () => {
    const targetGroupId = String(selectedGroupId || "").trim();
    const eventId = String(messageMeta?.sourceEventId || "").trim();
    if (!targetGroupId || !eventId) return;
    cancelMessageStatusRefresh();
    setMessageActionBusy("cancel-reply");
    try {
      const resp = await api.cancelReplyRequest(targetGroupId, eventId);
      if (!resp.ok) {
        if (useGroupStore.getState().selectedGroupId === targetGroupId) {
          showError(formatDaemonError(resp.error));
        }
        return;
      }
      if (
        useGroupStore.getState().selectedGroupId === targetGroupId &&
        useModalStore.getState().recipientsEventId === eventId
      ) {
        await refreshMessageStatus(eventId, { groupId: targetGroupId, requireOpen: true });
      }
    } finally {
      setMessageActionBusy("");
    }
  }, [
    cancelMessageStatusRefresh,
    messageMeta?.sourceEventId,
    refreshMessageStatus,
    selectedGroupId,
    showError,
  ]);

  const recipientsSourceEventId = String(messageMeta?.sourceEventId || "").trim();
  const recipientsLifecycleKey = useMemo(() => {
    if (!selectedGroupId || !recipientsSourceEventId || !messageMeta) return "";
    const selectedGroupMeta =
      groups.find((g) => String(g.group_id || "") === selectedGroupId) || null;
    const groupState = String(
      (groupDoc?.group_id === selectedGroupId ? groupDoc.state : undefined) ??
        selectedGroupMeta?.state ??
        "",
    );
    const actorById = new Map(actors.map((actor) => [String(actor.id || ""), actor]));
    const recipientStates = messageMeta.entries
      .filter((entry) => entry.id !== "user" && entry.id !== CHET_PRINCIPAL)
      .map((entry) => {
        const actor = actorById.get(entry.id);
        if (!actor) return `${entry.id}:missing`;
        const enabled = actor.enabled === false ? "0" : "1";
        const switching = hasPendingActorSwitch(groupDoc, actor, selectedGroupId) ? "1" : "0";
        return `${entry.id}:${enabled}:${switching}`;
      })
      .sort()
      .join("|");
    return `${groupState}#${recipientStates}`;
  }, [actors, groupDoc, groups, messageMeta, recipientsSourceEventId, selectedGroupId]);

  useEffect(() => {
    if (!selectedGroupId || !recipientsSourceEventId) return;
    void refreshMessageStatus(recipientsSourceEventId, {
      groupId: selectedGroupId,
      requireOpen: true,
    });
    return () => {
      cancelMessageStatusRefresh();
    };
  }, [
    cancelMessageStatusRefresh,
    recipientsLifecycleKey,
    recipientsSourceEventId,
    refreshMessageStatus,
    selectedGroupId,
  ]);

  // Handlers
  const handleUpdateSettings = async (settings: Partial<GroupSettings>): Promise<boolean> => {
    const targetGroupId = String(selectedGroupId || "").trim();
    if (!targetGroupId) return false;
    setBusy("settings-update");
    try {
      const resp = await api.updateSettings(targetGroupId, settings);
      if (!resp.ok) {
        throw new Error(formatGroupSettingsUpdateError(t, resp.error));
      }
      await refreshSettings(targetGroupId);
      return true;
    } finally {
      setBusy("");
    }
  };

  const handleMarkAllRead = async () => {
    if (!inboxTarget || inboxTarget.groupId !== selectedGroupId) return;
    const { groupId, actorId } = inboxTarget;
    if (inboxMessages.length === 0) return;
    const busyKey = `inbox-read:${groupId}:${actorId}`;
    setBusy(busyKey);
    try {
      const resp = await api.readInbox(groupId, actorId, inboxMessages.length);
      if (!resp.ok) {
        if (useInboxStore.getState().inboxTarget === inboxTarget) {
          showError(formatDaemonError(resp.error));
        }
        return;
      }
      const [inboxResp] = await Promise.all([
        api.fetchInbox(groupId, actorId),
        refreshActors(groupId, { includeUnread: true }),
      ]);
      if (inboxResp.ok) {
        setInboxMessages(inboxTarget, inboxResp.result.messages || []);
      }
    } finally {
      if (useUIStore.getState().busy === busyKey) setBusy("");
    }
  };

  const handleSaveGroupEdit = async () => {
    const targetGroupId = String(selectedGroupId || "").trim();
    if (!targetGroupId) return;
    setBusy("group-update");
    try {
      const resp = await api.updateGroup(targetGroupId, editGroupTitle, editGroupTopic);
      if (!resp.ok) {
        if (useGroupStore.getState().selectedGroupId === targetGroupId) {
          showError(formatDaemonError(resp.error));
        }
        return;
      }
      if (useGroupStore.getState().selectedGroupId === targetGroupId) {
        closeModal("groupEdit");
      }
      await refreshGroups();
      if (useGroupStore.getState().selectedGroupId === targetGroupId) {
        await loadGroup(targetGroupId);
      }
    } finally {
      setBusy("");
    }
  };

  // The editor closes only once the deletion is confirmed; cancelling keeps its unsaved edits.
  const handleDeleteGroup = () => onDeleteGroup(selectedGroupId, () => closeModal("groupEdit"));

  const handleResetGroup = async () => {
    if (!selectedGroupId) return;
    const constraints = constraintEntries(groupContext).length;
    const question = [
      t("resetGroupConfirm", { name: groupDoc?.title || selectedGroupId }),
      ...(constraints ? [t("resetGroupConstraints", { count: constraints })] : []),
    ].join("\n\n");
    if (!window.confirm(question)) return;
    const oldGroupId = selectedGroupId;
    setBusy("group-reset");
    try {
      const resp = await api.resetGroup(oldGroupId);
      if (!resp.ok) {
        showError(formatDaemonError(resp.error));
        return;
      }
      const result = resp.result || {};
      const newGroupId = String(result.new_group_id || result.group_id || "").trim();
      if (!newGroupId) {
        showError("group_reset_failed: missing new_group_id");
        return;
      }
      closeModal("groupEdit");
      useGroupStore.getState().setEvents([]);
      useGroupStore.getState().setActors([]);
      setGroupContext(null);
      setGroupSettings(null);
      await refreshGroups();
      setSelectedGroupId(newGroupId);
      await loadGroup(newGroupId);
      if (result.deleted_old === false) {
        showNotice({ message: t("resetGroupOldDeleteFailed") });
      }
    } finally {
      setBusy("");
    }
  };

  const handleCreateGroup = async () => {
    const path = createGroupPath.trim();
    if (!path) return;
    const dirName = path.split("/").filter(Boolean).pop() || "working-group";
    const title = createGroupName.trim() || dirName;
    setBusy("create");
    directoryBrowser.setError("");
    try {
      const resp = await api.createGroupWithScope(title, path);
      if (!resp.ok) {
        const message = formatDaemonError(resp.error);
        directoryBrowser.setError(message);
        showError(message);
        return;
      }
      const groupId = resp.result.group_id;
      resetCreateGroupForm();
      closeModal("createGroup");
      await refreshGroups();
      // Like a click in the Group list, this also leaves a remote Group or the waiting list.
      requestWorkspaceNavigation(() => {
        (onSelectGroup ?? setSelectedGroupId)(groupId);
        const ui = useUIStore.getState();
        if (ui.isSmallScreen) ui.setSidebarOpen(false);
      });
    } finally {
      setBusy("");
    }
  };

  const relaySourceGroupId = useMemo(() => {
    const fromStore = relaySource?.groupId ? String(relaySource.groupId) : "";
    if (fromStore.trim()) return fromStore.trim();
    return String(selectedGroupId || "").trim();
  }, [relaySource, selectedGroupId]);

  const relaySourceEvent = useMemo(() => {
    if (relaySource?.event) return relaySource.event;
    const eid = String(relayEventId || "").trim();
    if (!eid) return null;
    const fromWindow =
      chatWindow && String(chatWindow.groupId || "") === String(selectedGroupId || "")
        ? (chatWindow.events || []).find((ev) => String(ev.id || "") === eid) || null
        : null;
    if (fromWindow) return fromWindow;
    const fromLive = (events || []).find((ev) => String(ev.id || "") === eid) || null;
    if (fromLive) return fromLive;
    return (senderHistoryEvents || []).find((ev) => String(ev.id || "") === eid) || null;
  }, [chatWindow, events, relayEventId, relaySource, selectedGroupId, senderHistoryEvents]);

  const presentationReferenceEvents = useMemo(() => {
    const next = new Map<string, LedgerEvent>();
    for (const event of events || []) {
      if (!event?.id) continue;
      next.set(String(event.id), event);
    }
    for (const event of senderHistoryEvents || []) {
      if (!event?.id) continue;
      next.set(String(event.id), event);
    }
    if (chatWindow?.groupId === selectedGroupId) {
      for (const event of chatWindow.events || []) {
        if (!event?.id) continue;
        next.set(String(event.id), event);
      }
    }
    return Array.from(next.values());
  }, [chatWindow, events, selectedGroupId, senderHistoryEvents]);

  const presentationViewerSourceEvent = useMemo(() => {
    const focusEventId = String(presentationViewer?.focusEventId || "").trim();
    if (!focusEventId || presentationViewer?.groupId !== selectedGroupId) return null;
    return (
      presentationReferenceEvents.find((event) => String(event.id || "").trim() === focusEventId) ||
      null
    );
  }, [presentationReferenceEvents, presentationViewer, selectedGroupId]);

  const handleRelayMessage = async (
    dstGroupId: string,
    toTokens: string[],
    note: string,
    attachments: MessageAttachment[],
  ) => {
    const src = relaySourceEvent;
    const srcGroupId = relaySourceGroupId;
    const dstGroup = String(dstGroupId || "").trim();
    const srcEventId = src?.id ? String(src.id) : "";
    if (!src || !srcGroupId || !srcEventId) return;
    if (!dstGroup) return;

    const d = src.data as ChatMessageData | undefined;
    const srcQuoteText = typeof d?.quote_text === "string" ? d.quote_text.trim() : "";
    const relayText = forwardedMessageText(note, src);
    if (!relayText && !attachments.length) {
      showError(t("relayTextEmpty"));
      return;
    }

    const to = (toTokens || []).map((t) => String(t || "").trim()).filter((t) => t);

    setBusy("relay");
    try {
      const resp = await api.relayMessage(
        dstGroup,
        relayText,
        to,
        { groupId: srcGroupId, eventId: srcEventId },
        srcQuoteText,
        attachments,
      );
      if (!resp.ok) {
        showError(formatDaemonError(resp.error));
        return;
      }
      setRelayModal(null);
      await refreshGroups();
    } finally {
      setBusy("");
    }
  };

  const handlePresentationPublishUrl = useCallback(
    async (payload: { slotId: string; url: string; title: string; summary: string }) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid) return;
      setBusy("presentation-pin");
      try {
        const resp = await api.publishPresentationUrl(gid, payload);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setGroupPresentation(resp.result.presentation);
        setPresentationPin(null);
        setPresentationViewer({
          groupId: gid,
          slotId: resp.result.slot_id || payload.slotId,
          surface: "split",
        });
      } finally {
        setBusy("");
      }
    },
    [
      selectedGroupId,
      setBusy,
      setGroupPresentation,
      setPresentationPin,
      setPresentationViewer,
      showError,
    ],
  );

  const handlePresentationPublishFile = useCallback(
    async (payload: { slotId: string; file: File; title: string; summary: string }) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid) return;
      setBusy("presentation-pin");
      try {
        const resp = await api.publishPresentationUpload(gid, payload);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setGroupPresentation(resp.result.presentation);
        setPresentationPin(null);
        setPresentationViewer({
          groupId: gid,
          slotId: resp.result.slot_id || payload.slotId,
          surface: "split",
        });
      } finally {
        setBusy("");
      }
    },
    [
      selectedGroupId,
      setBusy,
      setGroupPresentation,
      setPresentationPin,
      setPresentationViewer,
      showError,
    ],
  );

  const handlePresentationPublishWorkspace = useCallback(
    async (payload: { slotId: string; path: string; title: string; summary: string }) => {
      const gid = String(selectedGroupId || "").trim();
      if (!gid) return;
      setBusy("presentation-pin");
      try {
        const resp = await api.publishPresentationWorkspace(gid, payload);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setGroupPresentation(resp.result.presentation);
        setPresentationPin(null);
        setPresentationViewer({
          groupId: gid,
          slotId: resp.result.slot_id || payload.slotId,
          surface: "split",
        });
      } finally {
        setBusy("");
      }
    },
    [
      selectedGroupId,
      setBusy,
      setGroupPresentation,
      setPresentationPin,
      setPresentationViewer,
      showError,
    ],
  );

  const handlePresentationClear = useCallback(
    async (slotId: string) => {
      const gid = String(selectedGroupId || "").trim();
      const normalizedSlotId = String(slotId || "").trim();
      if (!gid || !normalizedSlotId) return;
      const confirmed = window.confirm(
        t("chat:presentationClearConfirm", {
          index: Number(normalizedSlotId.replace("slot-", "") || 0) || normalizedSlotId,
          defaultValue: `Clear ${normalizedSlotId}?`,
        }),
      );
      if (!confirmed) return;
      setBusy("presentation-clear");
      try {
        const resp = await api.clearPresentationSlot(gid, normalizedSlotId);
        if (!resp.ok) {
          showError(formatDaemonError(resp.error));
          return;
        }
        setGroupPresentation(resp.result.presentation);
        setPresentationViewer(null);
        setPresentationPin(null);
        clearPresentationSlotAttention(gid, normalizedSlotId);
        forgetPresentationViewerSlot(gid, normalizedSlotId);
      } finally {
        setBusy("");
      }
    },
    [
      clearPresentationSlotAttention,
      forgetPresentationViewerSlot,
      selectedGroupId,
      setBusy,
      setGroupPresentation,
      setPresentationViewer,
      setPresentationPin,
      showError,
      t,
    ],
  );

  const handleQuotePresentationReference = useCallback(
    (payload: { slotId: string; ref?: PresentationMessageRef | null }) => {
      const gid = String(selectedGroupId || "").trim();
      const normalizedSlotId = String(payload.slotId || "").trim();
      if (!gid || !normalizedSlotId) return;
      const slot = findPresentationSlot(groupPresentation, normalizedSlotId);
      const ref = payload.ref || buildPresentationRefForSlot(slot);
      if (!ref) {
        showError(
          t("chat:presentationMissingCard", { defaultValue: "This presentation slot is empty." }),
        );
        return;
      }
      setQuotedPresentationRef(ref);
      setComposerDestGroupId(gid);
      setActiveTab("chat");
      setChatMobileSurface(gid, "messages");
      setGroupWorkView(gid, "messages");
      setPresentationViewer(null);
      window.setTimeout(() => composerRef.current?.focus(), 0);
    },
    [
      composerRef,
      groupPresentation,
      selectedGroupId,
      setActiveTab,
      setChatMobileSurface,
      setComposerDestGroupId,
      setGroupWorkView,
      setPresentationViewer,
      setQuotedPresentationRef,
      showError,
      t,
    ],
  );

  const handleOpenPresentationMessageContext = useCallback(
    async (eventId: string) => {
      const gid = String(selectedGroupId || "").trim();
      const eid = String(eventId || "").trim();
      if (!gid || !eid) return;
      if (
        !(await openChatWindow(gid, eid, { mode: "go" })) &&
        useGroupStore.getState().selectedGroupId === gid
      )
        showError(t("chat:notifications.messageUnavailable"));
    },
    [openChatWindow, selectedGroupId, showError, t],
  );

  const handleReplyToPresentationMessage = useCallback(
    async (event: LedgerEvent) => {
      const gid = String(selectedGroupId || "").trim();
      const eid = String(event.id || "").trim();
      if (!gid || !eid) return;
      const opening = handleOpenPresentationMessageContext(eid);
      onStartReply(event);
      await opening;
    },
    [handleOpenPresentationMessageContext, onStartReply, selectedGroupId],
  );

  return (
    <>
      <MobileMenuSheet
        isOpen={modals.mobileMenu}
        theme={theme}
        textScale={textScale}
        selectedGroupId={selectedGroupId}
        groupDoc={groupDoc}
        selectedGroupRunning={selectedGroupRunning}
        onClose={() => closeModal("mobileMenu")}
        onOpenFiles={
          isSmallScreen && selectedGroupId
            ? () => setChatMobileSurface(selectedGroupId, "files")
            : undefined
        }
        resources={
          isSmallScreen && selectedGroupId && (resourcePanel.tabs.length || lastClosedResources)
            ? {
                open: resourcePanel.tabs.length,
                onOpen: () => {
                  const store = useResourcePanelStore.getState();
                  if (resourcePanel.tabs.length) store.setOpen(selectedGroupId, true);
                  else if (lastClosedResources)
                    store.restore(selectedGroupId, lastClosedResources.id);
                },
              }
            : undefined
        }
        presentation={
          isSmallScreen && selectedGroupId && voiceHeaderKey
            ? {
                attention: Object.keys(presentationAttention[selectedGroupId] || {}).length > 0,
                onOpen: () => setChatMobileSurface(selectedGroupId, "presentation"),
              }
            : undefined
        }
        onThemeChange={onThemeChange}
        onTextScaleChange={onTextScaleChange}
        onOpenSearch={() => openModal("search")}
        onOpenContext={() => {
          openModal("context");
        }}
        onOpenSettings={() => openModal("settings")}
        canAccessAccount={canManageGroups}
        hostStatusAllowed={hostStatusAllowed}
        accountLabel={accountLabel}
        onOpenAccount={() => openSettingsTarget({ scope: "global", tab: "account" })}
        onOpenGroupEdit={
          canManageGroups
            ? () => {
                if (groupDoc) {
                  setEditGroupTitle(groupDoc.title || "");
                  setEditGroupTopic(groupDoc.topic || "");
                  openModal("groupEdit");
                }
              }
            : undefined
        }
      />

      {modals.relay && relayEventId ? (
        <RelayMessageModal
          key={`${selectedGroupId}:${relayEventId}`}
          isOpen={true}
          busy={busy === "relay"}
          srcGroupId={relaySourceGroupId}
          srcEvent={relaySourceEvent}
          srcActors={relaySourceGroupId === selectedGroupId ? actors : NO_ACTORS}
          groups={groups}
          onCancel={() => setRelayModal(null)}
          onSubmit={(dstGroupId, to, note, attachments) =>
            void handleRelayMessage(dstGroupId, to, note, attachments)
          }
        />
      ) : null}

      <PresentationPinModal
        key={
          presentationPin
            ? `${presentationPin.groupId}:${presentationPin.slotId}:${
                findPresentationSlot(groupPresentation, presentationPin?.slotId || "")?.card
                  ?.published_at || "empty"
              }:${presentationPin.workspacePath || ""}`
            : "presentation-pin-closed"
        }
        isOpen={!!presentationPin && presentationPin.groupId === selectedGroupId}
        groupId={selectedGroupId}
        isDark={isDark}
        slot={
          presentationPin?.groupId === selectedGroupId
            ? findPresentationSlot(groupPresentation, presentationPin?.slotId || "")
            : null
        }
        initialWorkspaceRelPath={presentationPin?.workspacePath || ""}
        busy={busy === "presentation-pin"}
        onClose={() => setPresentationPin(null)}
        onSubmitUrl={handlePresentationPublishUrl}
        onSubmitWorkspace={handlePresentationPublishWorkspace}
        onSubmitFile={handlePresentationPublishFile}
      />

      {presentationViewerSlotIds.length > 0 ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            {presentationViewerSlotIds.map((slotId) => {
              const slot = findPresentationSlot(groupPresentation, slotId);
              const version = String(slot?.card?.published_at || "empty").trim() || "empty";
              return (
                <PresentationViewerModal
                  key={`${selectedGroupId}:${slotId}:${version}`}
                  isOpen={
                    !!presentationViewer &&
                    presentationViewer.surface !== "split" &&
                    presentationViewer.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId
                  }
                  isDark={isDark}
                  readOnly={readOnly}
                  groupId={selectedGroupId}
                  slotId={slotId}
                  presentation={groupPresentation}
                  reuseExistingSession={
                    presentationViewer?.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId &&
                    presentationViewer.reuseExistingSession === true
                  }
                  focusRef={
                    presentationViewer?.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId
                      ? presentationViewer.focusRef || null
                      : null
                  }
                  focusEventId={
                    presentationViewer?.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId
                      ? presentationViewer.focusEventId || null
                      : null
                  }
                  sourceEvent={
                    presentationViewer?.groupId === selectedGroupId &&
                    presentationViewer.slotId === slotId
                      ? presentationViewerSourceEvent
                      : null
                  }
                  onSelectSlot={(nextSlotId) =>
                    setPresentationViewer({
                      groupId: selectedGroupId,
                      slotId: nextSlotId,
                      surface: "modal",
                      reuseExistingSession: presentationViewer?.reuseExistingSession,
                    })
                  }
                  onPinSlot={(nextSlotId) => {
                    setPresentationViewer(null);
                    setPresentationPin({ groupId: selectedGroupId, slotId: nextSlotId });
                  }}
                  onQuoteInChat={handleQuotePresentationReference}
                  onOpenMessageContext={(eventId) =>
                    void handleOpenPresentationMessageContext(eventId)
                  }
                  onReplyToMessage={(event) => void handleReplyToPresentationMessage(event)}
                  onReplaceSlot={(nextSlotId) => {
                    const gid = String(selectedGroupId || "").trim();
                    if (!gid || !nextSlotId) return;
                    setPresentationViewer(null);
                    setPresentationPin({ groupId: gid, slotId: nextSlotId });
                  }}
                  onClearSlot={(nextSlotId) => void handlePresentationClear(nextSlotId)}
                  supportsSplit={!isSmallScreen}
                  onOpenSplit={() => {
                    const gid = String(selectedGroupId || "").trim();
                    if (!gid || !presentationViewer) return;
                    setPresentationViewer({ ...presentationViewer, surface: "split" });
                  }}
                  onClose={() => setPresentationViewer(null)}
                />
              );
            })}
          </Suspense>
        </ErrorBoundary>
      ) : null}

      {modals.context ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            <ContextModal
              isOpen={modals.context}
              onClose={() => closeModal("context")}
              groupId={selectedGroupId}
              groupTitle={groupDoc?.group_id === selectedGroupId ? groupDoc.title : undefined}
              context={groupContext}
              initialTaskId={contextTaskId}
              initialPlace={contextPlace}
              onInitialTaskHandled={clearContextTask}
              onOpenContext={() => openContextModalData(fetchContext, selectedGroupId)}
              onSyncContext={() => syncContextModalData(fetchContext, selectedGroupId)}
              onOpenMessage={(eventId) => void handleOpenPresentationMessageContext(eventId)}
              isDark={isDark}
            />
          </Suspense>
        </ErrorBoundary>
      ) : null}

      {modals.settings ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            <SettingsModal
              codexVoice={codexVoice}
              isOpen={modals.settings}
              onClose={() => closeModal("settings")}
              settings={groupSettings}
              onUpdateSettings={handleUpdateSettings}
              onRegistryChanged={refreshGroups}
              busy={busy.startsWith("settings")}
              isDark={isDark}
              groupId={selectedGroupId}
              groupDoc={groupDoc}
              notificationsAllowed={notificationsAllowed === true}
              onSelectGroup={onSelectGroup}
              onOpenMember={onOpenMember}
            />
          </Suspense>
        </ErrorBoundary>
      ) : null}

      {/* Opens over the panel it came from; closing it returns there. */}
      {capabilityCenterGroupId !== null ? (
        <ErrorBoundary overlay>
          <Suspense fallback={<LazyModalFallback />}>
            <CapabilityCenterWorkspace
              isOpen
              onClose={() => setCapabilityCenter(null)}
              groupId={capabilityCenterGroupId}
              isDark={isDark}
            />
          </Suspense>
        </ErrorBoundary>
      ) : null}

      <RecipientsModal
        isOpen={!!messageMeta}
        isDark={isDark}
        toLabel={messageMeta?.toLabel || ""}
        statusKind={messageMeta?.statusKind || "read"}
        entries={messageMeta?.entries || []}
        disabledMailRecipients={disabledMailRecipients}
        currentErrors={currentErrors}
        messageMode={messageMeta?.messageMode || "send"}
        busyAction={messageActionBusy}
        remoteDelivery={
          messageMeta && "remoteDelivery" in messageMeta ? messageMeta.remoteDelivery : undefined
        }
        remoteCancellation={messageMetaEvent?._connect_cancellation}
        canCancelReply={Boolean(messageMeta?.canCancelReply)}
        onDeliver={(actorId, forceAmbiguous) => {
          void handleDeliverMessage(actorId, forceAmbiguous);
        }}
        onCancelReply={() => {
          void handleCancelReplyRequest();
        }}
        onClose={() => setRecipientsModal(null)}
      />

      <InboxModal
        isOpen={modals.inbox && inboxTarget?.groupId === selectedGroupId}
        isDark={isDark}
        actorId={inboxTarget?.actorId || ""}
        actors={actors}
        messages={inboxMessages}
        busy={busy}
        onClose={() => {
          clearInbox();
          closeModal("inbox");
        }}
        onMarkAllRead={handleMarkAllRead}
      />

      <GroupEditModal
        isOpen={modals.groupEdit}
        isDark={isDark}
        busy={busy}
        groupId={selectedGroupId || groupDoc?.group_id || ""}
        ccccHome={ccccHome}
        projectRoot={(() => {
          const key = String(groupDoc?.active_scope_key || "").trim();
          const scopes = Array.isArray(groupDoc?.scopes) ? groupDoc?.scopes : [];
          const active = scopes.find((s) => String(s?.scope_key || "").trim() === key);
          const url = String(active?.url || scopes[0]?.url || "").trim();
          return url;
        })()}
        title={editGroupTitle}
        topic={editGroupTopic}
        onChangeTitle={setEditGroupTitle}
        onChangeTopic={setEditGroupTopic}
        onSave={handleSaveGroupEdit}
        onCancel={() => closeModal("groupEdit")}
        onReset={handleResetGroup}
        onDelete={handleDeleteGroup}
      />

      <ActorConfigModal
        mode="edit"
        initialSection={editingActorSection}
        isOpen={!!editingActor}
        isDark={isDark}
        busy={busy}
        groupId={selectedGroupId || groupDoc?.group_id || ""}
        scopes={groupDoc?.group_id === selectedGroupId ? groupDoc.scopes : undefined}
        activeScopeKey={
          groupDoc?.group_id === selectedGroupId ? groupDoc.active_scope_key : undefined
        }
        onScopeAttached={
          groupDoc?.group_id === selectedGroupId ? handleActorScopeAttached : undefined
        }
        actorId={editingActor?.id || ""}
        groupRole={editingRosterActor?.role || editingActor?.role || "peer"}
        avatarUrl={editingActor?.avatar_url || undefined}
        avatarBadge={editingActor?.avatar_badge || undefined}
        hasCustomAvatar={!!editingActor?.has_custom_avatar}
        isRunning={!!(editingActor && (editingActor.running ?? editingActor.enabled ?? false))}
        savedRuntime={editingActor?.runtime || "codex"}
        savedActor={editingActor || undefined}
        savedActorNotes={savedActorNotes}
        runtimes={runtimes}
        runtime={editActorRuntime}
        onChangeRuntime={setEditActorRuntime}
        command={editActorCommand}
        onChangeCommand={setEditActorCommand}
        title={editActorTitle}
        onChangeTitle={setEditActorTitle}
        actorNotes={editActorNotes}
        onChangeActorNotes={setEditActorNotes}
        actorNotesBusy={editActorNotesBusy}
        actorNotesError={editActorNotesError}
        onRetryActorNotes={retryEditActorNotes}
        capabilityAutoloadText={editActorCapabilityAutoloadText}
        onChangeCapabilityAutoloadText={setEditActorCapabilityAutoloadText}
        onSave={handleSaveEditActorOnly}
        onSaveAndRestart={handleSaveEditActorAndRestart}
        onSaveBasics={handleSaveEditActorBasics}
        onSetForeman={editingRosterActor ? handleSetEditActorForeman : undefined}
        setForemanBlockedReason={
          editingRosterActor?.runtime_retired
            ? t("common:daemonErrors.runtime_retired")
            : groupDoc?.group_id === selectedGroupId &&
                groupDoc?.state === "stopped" &&
                groupDoc.running === false &&
                membersSeenStopped
              ? undefined
              : t("actors:setForemanStopFirst")
        }
        linkedProfileId={String(editingActor?.profile_id || "") || undefined}
        linkedProfileScope={
          (String(editingActor?.profile_scope || "global").trim() || "global") as "global" | "user"
        }
        linkedProfileOwner={String(editingActor?.profile_owner || "").trim() || undefined}
        actorProfiles={actorProfiles}
        actorProfilesBusy={actorProfilesBusy}
        onRequestActorProfiles={loadActorProfiles}
        onSaveAsProfile={handleSaveEditActorAsProfile}
        onAvatarChanged={async (updated, previous) => {
          const current = useModalStore.getState().editingActor;
          const sameVisit =
            useGroupStore.getState().selectedGroupId === selectedGroupId &&
            current &&
            previous &&
            current.updated_at === previous.updated_at &&
            sameActorConfiguration(current, previous) &&
            // Listing computes the effective role from Group order, while an
            // actor_update response can contain the absent stored role.
            sameActorConfiguration(previous, { ...updated, role: previous.role }) &&
            typeof updated.updated_at === "string";
          if (sameVisit) {
            setEditingActor(
              api.actorWithAvatar(selectedGroupId || "", {
                ...current,
                updated_at: updated.updated_at,
                avatar_asset_path: updated.avatar_asset_path,
                avatar_badge: updated.avatar_badge,
              }),
            );
          }
          await refreshActors(selectedGroupId || undefined);
          return Boolean(sameVisit);
        }}
        onCancel={handleCancelEditActor}
      />

      <CreateGroupModal
        isOpen={modals.createGroup}
        isDark={isDark}
        busy={busy}
        dirSuggestions={dirSuggestions}
        dirItems={dirItems}
        currentDir={currentDir}
        parentDir={parentDir}
        showDirBrowser={showDirBrowser}
        createGroupPath={createGroupPath}
        setCreateGroupPath={setCreateGroupPath}
        createGroupName={createGroupName}
        setCreateGroupName={setCreateGroupName}
        dirBrowseError={directoryBrowser.error}
        dirCreateError={directoryBrowser.createError}
        onClearDirCreateError={directoryBrowser.clearCreateError}
        onRetryDir={
          directoryBrowser.retryPath
            ? () => void directoryBrowser.retryCreatedDirectory()
            : undefined
        }
        creatingDirectory={directoryBrowser.creating}
        onFetchDirContents={directoryBrowser.fetchContents}
        onCreateDirectory={directoryBrowser.createDirectory}
        onCreateGroup={handleCreateGroup}
        onSelectGroup={onSelectGroup ?? setSelectedGroupId}
        onClose={() => closeModal("createGroup")}
        onCancelAndReset={() => {
          closeModal("createGroup");
          resetCreateGroupForm();
          directoryBrowser.setError("");
          directoryBrowser.clearCreateError();
        }}
      />

      <ActorConfigModal
        key={`create-actor-${selectedGroupId}`}
        mode="create"
        initialExistingSessions={!!selectedGroupId && existingSessionsGroupId === selectedGroupId}
        onSelectGroup={onSelectGroup}
        groupId={selectedGroupId || groupDoc?.group_id || ""}
        scopes={groupDoc?.group_id === selectedGroupId ? groupDoc.scopes : undefined}
        activeScopeKey={
          groupDoc?.group_id === selectedGroupId ? groupDoc.active_scope_key : undefined
        }
        onScopeAttached={
          groupDoc?.group_id === selectedGroupId ? handleActorScopeAttached : undefined
        }
        isOpen={modals.addActor}
        isDark={isDark}
        busy={busy}
        hasForeman={hasForeman}
        runtimes={runtimes}
        suggestedActorId={suggestedActorId}
        actorId={newActorId}
        onChangeActorId={setNewActorId}
        role={newActorRole}
        onChangeRole={setNewActorRole}
        useProfile={newActorUseProfile}
        onChangeUseProfile={setNewActorUseProfile}
        profileId={newActorProfileId}
        onChangeProfileId={setNewActorProfileId}
        actorProfiles={actorProfiles}
        actorProfilesBusy={actorProfilesBusy}
        onRequestActorProfiles={loadActorProfiles}
        runtime={newActorRuntime}
        onChangeRuntime={pickNewActorRuntime}
        command={newActorCommand}
        onChangeCommand={setNewActorCommand}
        useDefaultCommand={newActorUseDefaultCommand}
        onChangeUseDefaultCommand={setNewActorUseDefaultCommand}
        secretsSetText={newActorSecretsSetText}
        onChangeSecretsSetText={setNewActorSecretsSetText}
        capabilityAutoloadText={newActorCapabilityAutoloadText}
        onChangeCapabilityAutoloadText={setNewActorCapabilityAutoloadText}
        actorNotes={newActorNotes}
        onChangeActorNotes={setNewActorNotes}
        error={addActorError}
        onChangeError={setAddActorError}
        canSubmit={canAddActor}
        submitDisabledReason={addActorDisabledReason}
        onCreate={handleAddActor}
        onSaveAsProfile={handleSaveNewActorAsProfile}
        onCancel={handleCloseAddActor}
      />
    </>
  );
}
