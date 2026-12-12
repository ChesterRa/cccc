import { vi } from "vite-plus/test";
import type { ChetConversation } from "./useChetConversation";
import type { useCodexVoiceAnalystSettings } from "../codexVoice/useCodexVoiceAnalystSettings";

/** A loaded, empty Chet conversation for surfaces that only host it. */
export function chetConversationStub(overrides: Partial<ChetConversation> = {}): ChetConversation {
  return {
    items: [],
    loaded: true,
    skipped: 0,
    historyError: "",
    hasOlder: false,
    loadingOlder: false,
    loadOlder: vi.fn(async () => {}),
    status: null,
    appliedStatusSeq: 0,
    draft: "",
    storageAvailable: true,
    setText: vi.fn(),
    send: vi.fn(),
    retry: vi.fn(),
    sendAgain: vi.fn(),
    resentIds: new Set(),
    putBack: vi.fn(),
    dismiss: vi.fn(),
    problems: new Map(),
    composerProblem: null,
    clearComposerProblem: vi.fn(),
    duplicateRisk: false,
    working: false,
    unread: false,
    statusError: null,
    lifecycle: "not_started",
    settledLifecycle: "not_started",
    lifecycleAction: null,
    lifecycleError: null,
    startChet: vi.fn(async () => {}),
    startNewChet: vi.fn(async () => {}),
    stopChet: vi.fn(async () => {}),
    restartChet: vi.fn(async () => {}),
    restartOutcome: null,
    clearLifecycleFeedback: vi.fn(),
    ...overrides,
  };
}

type ChetSettingsForm = ReturnType<typeof useCodexVoiceAnalystSettings>;

/** A saved, unchanged Chet Runtime draft for panels that host its edit dialog. */
export function chetSettingsFormStub(overrides: Partial<ChetSettingsForm> = {}): ChetSettingsForm {
  return {
    hasChanges: false,
    discard: vi.fn(),
    settings: {
      runtime: "codex",
      command: "",
      profile_id: "",
      profile_scope: "global",
      profile_owner: "",
    },
    mode: "custom",
    compatibleProfiles: [],
    profileIdentity: "",
    selectedProfile: undefined,
    acceptProfile: vi.fn(),
    environmentKeys: [],
    environmentChanges: { setVars: {}, unsetKeys: [], clear: false },
    loading: false,
    environmentRefreshing: false,
    settingsLoadFailed: false,
    saving: false,
    profileSaving: false,
    error: "",
    saved: "",
    callActive: false,
    analystBusy: false,
    editingDisabled: false,
    saveDisabled: true,
    changeMode: vi.fn(),
    selectProfile: vi.fn(),
    refreshEnvironment: vi.fn(async () => {}),
    setCommand: vi.fn(),
    setRuntime: vi.fn(),
    defaultCommand: "codex",
    useDefaultCommand: true,
    setUseDefaultCommand: vi.fn(),
    setEnvironmentChanges: vi.fn(),
    saveAsProfile: vi.fn(async () => {}),
    save: vi.fn(async () => {}),
    ...overrides,
  } as unknown as ChetSettingsForm;
}

/** The edit-dialog props Chet's panel takes, for tests that do not open the dialog. */
export function chetPanelSettingsProps() {
  return { settingsForm: chetSettingsFormStub(), onSettingsActiveChange: vi.fn() };
}
