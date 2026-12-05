// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { useModalStore, useUIStore } from "../../stores";
import type { ActorSecretChanges } from "./actorSecretManagerModel";
import { ANTIGRAVITY_ACP_LOGIN } from "../../utils/commandError";
const mocks = vi.hoisted(() => ({ env: vi.fn() }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api", () => ({
  fetchActorPrivateEnvKeys: (...a: unknown[]) => mocks.env(...a),
  fetchActorProfilePrivateEnvKeys: (...a: unknown[]) => mocks.env(...a),
}));
vi.mock("../CapabilityPicker", () => ({ CapabilityPicker: () => <div>capability-picker</div> }));
vi.mock("../RolePresetPicker", () => ({ RolePresetPicker: () => <div>actor-preset</div> }));
vi.mock("./ModalFrame", () => ({
  ModalFrame: ({ children, footerActions }: { children: ReactNode; footerActions: ReactNode }) => (
    <div>
      {children}
      {footerActions}
    </div>
  ),
}));
vi.mock("./ActorSecretManager", () => ({
  ActorSecretManager: ({
    changes,
    onChangesChange,
  }: {
    changes: ActorSecretChanges;
    onChangesChange: (c: ActorSecretChanges) => void;
  }) => (
    <button
      onClick={() =>
        onChangesChange({ ...changes, setVars: { FIXTURE_KEY: "synthetic" }, clearAll: false })
      }
    >
      stage-env-draft
    </button>
  ),
}));
import { ActorConfigModal, type EditActorConfigProps } from "./ActorConfigModal";

// What the daemon's refusal reads like once formatDaemonError has kept its code.
const LOGIN_REFUSAL = `antigravity_login_required: Complete separate Antigravity ACP login on the CCCC host with \`${ANTIGRAVITY_ACP_LOGIN}\`, then start it again.`;

describe("Save and restart errors in the Agent editor", () => {
  const host = document.createElement("div");
  let root: ReturnType<typeof createRoot>;
  const props = (failure: string): EditActorConfigProps => ({
    mode: "edit",
    isOpen: true,
    isDark: false,
    busy: "",
    groupId: "g_fixture",
    actorId: "alpha",
    isRunning: true,
    savedRuntime: "antigravity",
    savedActor: {
      id: "alpha",
      runtime: "antigravity",
      runtime_mode: "acp",
      command: ["agy"],
      title: "Alpha",
    },
    runtimes: [],
    runtime: "antigravity",
    onChangeRuntime: vi.fn(),
    command: "agy",
    onChangeCommand: vi.fn(),
    title: "Alpha",
    onChangeTitle: vi.fn(),
    actorNotes: "",
    onChangeActorNotes: vi.fn(),
    capabilityAutoloadText: "",
    onChangeCapabilityAutoloadText: vi.fn(),
    actorProfiles: [],
    actorProfilesBusy: false,
    onSaveAsProfile: vi.fn(),
    onSave: vi.fn().mockResolvedValue(undefined),
    onSaveAndRestart: vi.fn().mockRejectedValue(new Error(failure)),
    onCancel: vi.fn(),
  });
  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    vi.clearAllMocks();
    useModalStore.getState().closeModal("settings");
    document.body.append(host);
    root = createRoot(host);
    mocks.env.mockResolvedValue({ ok: true, result: { keys: [] } });
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });
  const button = (label: string) =>
    [...host.querySelectorAll("button")].filter((b) => b.textContent === label).at(-1)!;
  const failRestart = async (failure: string) => {
    const previous = useUIStore.getState();
    useUIStore.setState({ isWebAdmin: true, webReadOnly: false });
    try {
      const p = props(failure);
      await act(async () => root.render(<ActorConfigModal {...p} />));
      await act(async () => button("stage-env-draft").click());
      await act(async () => button("saveAndRestart").click());
      expect(p.onSaveAndRestart).toHaveBeenCalledOnce();
    } finally {
      useUIStore.setState(previous, true);
    }
  };

  it("shows a login refusal with the same command and copy key as the error toast", async () => {
    await failRestart(LOGIN_REFUSAL);
    const view = host.querySelector('[data-command-error="antigravity_acp_login"]');
    expect(view?.textContent).toContain("commandError.antigravityAcpLogin");
    expect(view?.querySelector("code")?.textContent).toBe(ANTIGRAVITY_ACP_LOGIN);
    expect(view?.querySelector("button")?.textContent).toBe("commandError.copy");
    expect(view?.querySelector("details")?.textContent).toContain(LOGIN_REFUSAL);
  });

  it("keeps any other failure as its own words", async () => {
    const failure = "io_error: ACP session/load failed (code -32002): Session not found";
    await failRestart(failure);
    expect(host.querySelector("[data-command-error]")).toBeNull();
    expect(host.querySelector('[data-settings-notice="error"]')?.textContent).toBe(failure);
  });
});
