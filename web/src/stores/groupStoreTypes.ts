import type {
  Actor,
  GroupContext,
  GroupDoc,
  GroupMeta,
  GroupPresentation,
  GroupRuntimeStatus,
  GroupSettings,
  HeadlessStreamEvent,
  LedgerEvent,
  LedgerEventStatusPayload,
  RuntimeInfo,
  StreamingActivity,
} from "../types";
import type {
  ChatWindowOptions,
  ChatWindowState,
  GroupChatBucket,
  ObligationStatusPatch,
} from "./groupStoreCore";

export interface GroupState {
  groups: GroupMeta[];
  /** A Group list has been loaded, possibly an empty one. */
  groupsLoaded: boolean;
  /** Initial reads ended without a usable list. A later refresh can still supply it. */
  initialGroupsFailed: boolean;
  groupOrder: string[];
  archivedGroupIds: string[];
  selectedGroupId: string;
  /** The open Group was picked by the page itself, after it had loaded. */
  openedByPage: boolean;
  chatByGroup: Record<string, GroupChatBucket>;
  groupDoc: GroupDoc | null;
  actors: Actor[];
  internalRuntimeActorsByGroup: Record<string, Actor[]>;
  groupContext: GroupContext | null;
  groupSettings: GroupSettings | null;
  groupPresentation: GroupPresentation | null;
  runtimes: RuntimeInfo[];
  runtimeDetectionStatus: "idle" | "loading" | "ready" | "error";
  selectedGroupActorsHydrating: boolean;
  selectedGroupActorStatusProvisional: boolean;

  setGroups: (groups: GroupMeta[]) => void;
  setGroupOrder: (order: string[]) => void;
  reorderGroupsInSection: (
    section: "working" | "archived",
    fromIndex: number,
    toIndex: number,
  ) => void;
  archiveGroup: (groupId: string) => void;
  restoreGroup: (groupId: string) => void;
  getOrderedGroups: () => GroupMeta[];
  /** `byPage`: the page needed a Group to show and nobody chose this one. */
  setSelectedGroupId: (id: string, byPage?: boolean) => void;
  setGroupDoc: (doc: GroupDoc | null) => void;
  setEvents: (events: LedgerEvent[], groupId?: string, sourceEvents?: LedgerEvent[]) => void;
  setSenderHistory: (history: GroupChatBucket["senderHistory"], groupId: string) => void;
  mergeEventStatuses: (
    statuses: Record<string, LedgerEventStatusPayload>,
    groupId?: string,
  ) => void;
  appendEvent: (event: LedgerEvent, groupId?: string) => void;
  appendHeadlessEvent: (event: HeadlessStreamEvent, groupId?: string) => void;
  upsertStreamingEvent: (event: LedgerEvent, groupId?: string) => void;
  upsertStreamingText: (streamId: string, text: string, groupId?: string) => void;
  upsertStreamingActivities: (
    streamId: string,
    activities: StreamingActivity[],
    groupId?: string,
  ) => void;
  upsertStreamingActivity: (
    actorId: string,
    match: { pendingEventId?: string; streamId?: string },
    activity: StreamingActivity,
    groupId?: string,
  ) => void;
  removeStreamingEvent: (streamId: string, groupId?: string) => void;
  removeStreamingEventsByPrefix: (streamIdPrefix: string, groupId?: string) => void;
  promoteStreamingEventsByPrefix: (
    streamIdPrefix: string,
    pendingEventId: string,
    groupId?: string,
  ) => void;
  promoteStreamingEventToStream: (
    actorId: string,
    pendingEventId: string,
    streamId: string,
    groupId?: string,
  ) => void;
  reconcileStreamingMessage: (args: {
    actorId: string;
    pendingEventId?: string;
    streamId: string;
    ts: string;
    firstTextTs?: string;
    fullText: string;
    eventText: string;
    activities: StreamingActivity[];
    completed: boolean;
    transientStream: boolean;
    phase?: string;
    groupId?: string;
  }) => void;
  completeStreamingEventsForActor: (actorId: string, groupId?: string, streamId?: string) => void;
  clearStreamingEventsForActor: (actorId: string, groupId?: string, streamId?: string) => void;
  clearEmptyStreamingEventsForActor: (actorId: string, groupId?: string, streamId?: string) => void;
  clearTransientStreamingEventsForActor: (
    actorId: string,
    groupId?: string,
    streamId?: string,
  ) => void;
  clearStreamingPlaceholder: (actorId: string, pendingEventId: string, groupId?: string) => void;
  prependEvents: (events: LedgerEvent[], groupId?: string) => void;
  setChatWindow: (w: ChatWindowState | null, groupId?: string) => void;
  setActors: (actors: Actor[]) => void;
  updateGroupRuntimeState: (groupId: string, patch: Partial<GroupRuntimeStatus>) => void;
  /** From the live stream: newer than any Group list still being read. */
  applyGroupErrorCount: (groupId: string, count: number) => void;
  incrementActorUnread: (actorIds: string[]) => void;
  incrementWebModelQueued: (actorIds: string[]) => void;
  updateActorActivity: (
    updates: Array<{
      id: string;
      idle_seconds?: number | null;
      /** Omitted when the daemon could not observe the agent. */
      running?: boolean;
      effective_working_state?: string;
      effective_working_reason?: string;
      terminal_program_status?: Actor["terminal_program_status"];
      effective_working_updated_at?: string | null;
      effective_active_task_id?: string | null;
      runtime_session_status?: string | null;
      runtime_session_resume_eligible?: boolean | null;
      runtime_session_last_resume_error?: string | null;
      runtime_observation_error?: string;
      web_model_delivery_attention?: Actor["web_model_delivery_attention"];
    }>,
    groupId: string,
    terminalProgramOnly?: boolean,
  ) => void;
  setGroupContext: (ctx: GroupContext | null) => void;
  setGroupSettings: (settings: GroupSettings | null) => void;
  setGroupPresentation: (presentation: GroupPresentation | null) => void;
  setRuntimes: (runtimes: RuntimeInfo[]) => void;
  refreshRuntimes: () => Promise<void>;
  updateReadStatus: (eventId: string, actorId: string, groupId?: string) => void;
  updateObligationStatus: (eventId: string, patch: ObligationStatusPatch, groupId?: string) => void;
  setHasMoreHistory: (v: boolean, groupId?: string) => void;
  setIsLoadingHistory: (v: boolean, groupId?: string) => void;
  setIsChatWindowLoading: (v: boolean, groupId?: string) => void;

  refreshGroups: () => Promise<void>;
  refreshActors: (groupId?: string, opts?: { includeUnread?: boolean }) => Promise<void>;
  refreshInternalRuntimeActors: (groupId?: string) => Promise<void>;
  refreshSettings: (groupId?: string) => Promise<void>;
  /** False when the read failed or was superseded by a newer request. */
  refreshPresentation: (groupId?: string) => Promise<boolean>;
  loadGroup: (groupId: string) => Promise<void>;
  warmGroup: (groupId: string) => Promise<void>;
  loadMoreHistory: (groupId?: string) => Promise<void | false>;
  /** False when the active request could not show the requested message. */
  openChatWindow: (
    groupId: string,
    centerEventId: string,
    options?: ChatWindowOptions,
  ) => Promise<boolean>;
  settleChatWindowPending: (groupId: string, requestId?: number) => void;
  loadMoreChatWindowAfter: (groupId: string) => Promise<void>;
  closeChatWindow: (groupId?: string) => void;
}

export type GroupStoreSet = (
  partial:
    | GroupState
    | Partial<GroupState>
    | ((state: GroupState) => GroupState | Partial<GroupState>),
) => void;

export type GroupStoreGet = () => GroupState;

export type GroupStoreAsyncActions = Pick<
  GroupState,
  | "refreshGroups"
  | "refreshActors"
  | "refreshInternalRuntimeActors"
  | "refreshSettings"
  | "refreshPresentation"
  | "loadGroup"
  | "warmGroup"
  | "loadMoreHistory"
  | "openChatWindow"
  | "settleChatWindowPending"
  | "loadMoreChatWindowAfter"
  | "closeChatWindow"
>;
