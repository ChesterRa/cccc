// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { Actor } from "../../types";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api", () => ({
  fetchActorPrivateEnvKeys: vi.fn().mockResolvedValue({ ok: true, result: { keys: [] } }),
  fetchActorProfilePrivateEnvKeys: vi.fn().mockResolvedValue({ ok: true, result: { keys: [] } }),
}));
vi.mock("../CapabilityPicker", () => ({ CapabilityPicker: () => null }));
vi.mock("../RolePresetPicker", () => ({ RolePresetPicker: () => null }));
vi.mock("../ActorAvatarField", () => ({ ActorAvatarField: () => null }));
vi.mock("./ActorSecretManager", () => ({ ActorSecretManager: () => null }));
vi.mock("./ModalFrame", () => ({
  ModalFrame: ({ children, footerActions }: { children: ReactNode; footerActions: ReactNode }) => (
    <div>
      {children}
      {footerActions}
    </div>
  ),
}));
import { ActorConfigModal, type EditActorConfigProps } from "./ActorConfigModal";

describe("Make Foreman in the Agent editor", () => {
  const host = document.createElement("div");
  let root: ReturnType<typeof createRoot>;
  const savedActor = { id: "iron-1", runtime: "codex", role: "peer" } as Actor;
  const props = (overrides: Partial<EditActorConfigProps> = {}): EditActorConfigProps => ({
    mode: "edit",
    isOpen: true,
    isDark: false,
    busy: "",
    groupId: "g_fixture",
    actorId: "iron-1",
    groupRole: "peer",
    isRunning: false,
    savedRuntime: "codex",
    savedActor,
    runtimes: [],
    runtime: "codex",
    onChangeRuntime: vi.fn(),
    command: "codex",
    onChangeCommand: vi.fn(),
    title: "Fe",
    onChangeTitle: vi.fn(),
    actorNotes: "",
    onChangeActorNotes: vi.fn(),
    capabilityAutoloadText: "",
    onChangeCapabilityAutoloadText: vi.fn(),
    actorProfiles: [],
    actorProfilesBusy: false,
    onSaveAsProfile: vi.fn(),
    onSave: vi.fn().mockResolvedValue(undefined),
    onSaveAndRestart: vi.fn().mockResolvedValue(undefined),
    onAvatarChanged: vi.fn().mockResolvedValue(true),
    onCancel: vi.fn(),
    onSetForeman: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  });
  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    document.body.append(host);
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });
  const key = () => host.querySelector<HTMLButtonElement>("[data-set-foreman]");

  it("makes a saved peer the Foreman while the Group is stopped", async () => {
    const p = props();
    await act(async () => root.render(<ActorConfigModal {...p} />));
    expect(key()?.textContent).toBe("setForeman");
    expect(key()?.getAttribute("aria-disabled")).toBeNull();
    await act(async () => key()!.click());
    expect(p.onSetForeman).toHaveBeenCalledOnce();
  });

  it("keeps the key visible with the reason while the Group runs", async () => {
    const p = props({ setForemanBlockedReason: "actors:setForemanStopFirst" });
    await act(async () => root.render(<ActorConfigModal {...p} />));
    expect(key()?.getAttribute("aria-disabled")).toBe("true");
    expect(key()?.title).toBe("actors:setForemanStopFirst");
    await act(async () => key()!.click());
    expect(p.onSetForeman).not.toHaveBeenCalled();
  });

  it("is not offered to the Foreman", async () => {
    await act(async () => root.render(<ActorConfigModal {...props({ groupRole: "foreman" })} />));
    expect(key()).toBeNull();
  });

  it("shows the daemon's refusal", async () => {
    const p = props({
      onSetForeman: vi
        .fn()
        .mockRejectedValue(new Error("Stop the Group first (group_not_stopped).")),
    });
    await act(async () => root.render(<ActorConfigModal {...p} />));
    await act(async () => key()!.click());
    expect(host.querySelector('[role="alert"]')?.textContent).toBe(
      "Stop the Group first (group_not_stopped).",
    );
  });
});
