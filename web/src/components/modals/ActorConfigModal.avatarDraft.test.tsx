// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { ActorAvatarBadge } from "../../types";
import { useModalStore } from "../../stores";

const mocks = vi.hoisted(() => ({ env: vi.fn(), setBadge: vi.fn() }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api", () => ({
  fetchActorPrivateEnvKeys: (...a: unknown[]) => mocks.env(...a),
  fetchActorProfilePrivateEnvKeys: (...a: unknown[]) => mocks.env(...a),
  setActorAvatarBadge: (...a: unknown[]) => mocks.setBadge(...a),
}));
vi.mock("../CapabilityPicker", () => ({ CapabilityPicker: () => null }));
vi.mock("../RolePresetPicker", () => ({ RolePresetPicker: () => null }));
vi.mock("./ActorSecretManager", () => ({ ActorSecretManager: () => null }));
vi.mock("./ModalFrame", () => ({
  ModalFrame: ({ children, footerActions }: { children: ReactNode; footerActions: ReactNode }) => (
    <div>
      {children}
      {footerActions}
    </div>
  ),
}));
// The field reports a draft the way the real one does; its own behaviour is tested separately.
vi.mock("../ActorAvatarField", () => ({
  ActorAvatarField: ({
    onDraftBadgeChange,
  }: {
    onDraftBadgeChange?: (badge: ActorAvatarBadge | null, invalid: boolean) => void;
  }) => (
    <div>
      <button
        type="button"
        onClick={() => onDraftBadgeChange?.({ text: "Cu", color: "teal" }, false)}
      >
        fixture pending badge
      </button>
      <button type="button" onClick={() => onDraftBadgeChange?.(null, true)}>
        fixture invalid badge
      </button>
      <button type="button" onClick={() => onDraftBadgeChange?.(null, false)}>
        fixture nothing pending
      </button>
    </div>
  ),
}));
import { ActorConfigModal, type EditActorConfigProps } from "./ActorConfigModal";

describe("Unapplied initials in the Agent editor", () => {
  const host = document.createElement("div");
  let root: ReturnType<typeof createRoot>;
  const props = (): EditActorConfigProps => ({
    mode: "edit",
    isOpen: true,
    isDark: false,
    busy: "",
    groupId: "g_fixture",
    actorId: "iron-1",
    isRunning: false,
    savedRuntime: "codex",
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
  });
  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    vi.clearAllMocks();
    useModalStore.getState().closeModal("settings");
    document.body.append(host);
    root = createRoot(host);
    mocks.env.mockResolvedValue({ ok: true, result: { keys: [] } });
    mocks.setBadge.mockResolvedValue({
      ok: true,
      result: { actor: { id: "iron-1", avatar_badge: { text: "Cu", color: "teal" } } },
    });
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });
  const button = (label: string) =>
    [...host.querySelectorAll("button")].find((b) => b.textContent === label);

  it("shows Done and closes without saving when nothing changed", async () => {
    const p = props();
    await act(async () => root.render(<ActorConfigModal {...p} />));
    expect(button("common:cancel")).toBeUndefined();
    await act(async () => button("common:done")!.click());
    expect(mocks.setBadge).not.toHaveBeenCalled();
    expect(p.onCancel).toHaveBeenCalledOnce();
  });

  it("applies unapplied initials on Save, then closes", async () => {
    const p = props();
    await act(async () => root.render(<ActorConfigModal {...p} />));
    await act(async () => button("fixture pending badge")!.click());
    // A badge alone never offers a restart.
    expect(button("saveAndRestart")).toBeUndefined();
    await act(async () => button("common:save")!.click());
    expect(mocks.setBadge).toHaveBeenCalledWith("g_fixture", "iron-1", {
      initials: "Cu",
      color: "teal",
    });
    expect(p.onAvatarChanged).toHaveBeenCalledOnce();
    expect(p.onSave).not.toHaveBeenCalled();
    expect(p.onCancel).toHaveBeenCalledOnce();
  });

  it("discards unapplied initials on Cancel", async () => {
    const p = props();
    await act(async () => root.render(<ActorConfigModal {...p} />));
    await act(async () => button("fixture pending badge")!.click());
    await act(async () => button("common:cancel")!.click());
    expect(mocks.setBadge).not.toHaveBeenCalled();
    expect(p.onCancel).toHaveBeenCalledOnce();
  });

  it("keeps the dialog open with an error when the initials are invalid", async () => {
    const p = props();
    await act(async () => root.render(<ActorConfigModal {...p} />));
    await act(async () => button("fixture invalid badge")!.click());
    await act(async () => button("common:save")!.click());
    expect(mocks.setBadge).not.toHaveBeenCalled();
    expect(p.onCancel).not.toHaveBeenCalled();
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("avatarInvalidInitials");
  });

  it("asks for Apply before saving other changes, so nothing is written ahead of a confirmation", async () => {
    const p = props();
    await act(async () => root.render(<ActorConfigModal {...p} />));
    // A form change offers Save & Restart.
    await act(async () => root.render(<ActorConfigModal {...p} title="Fe 2" />));
    await act(async () => button("fixture pending badge")!.click());
    for (const label of ["saveAndRestart", "common:save"]) {
      await act(async () => button(label)!.click());
      expect(host.querySelector('[role="alert"]')?.textContent).toBe("avatarDraftIncomplete");
    }
    expect(mocks.setBadge).not.toHaveBeenCalled();
    expect(p.onSaveAndRestart).not.toHaveBeenCalled();
    expect(p.onSave).not.toHaveBeenCalled();
    expect(p.onCancel).not.toHaveBeenCalled();

    // Invalid initials are named as such, since Apply is unavailable for them.
    await act(async () => button("fixture invalid badge")!.click());
    await act(async () => button("common:save")!.click());
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("avatarInvalidInitials");
    expect(mocks.setBadge).not.toHaveBeenCalled();

    // Once the initials are applied, the field reports nothing pending and Save & Restart proceeds.
    await act(async () => button("fixture nothing pending")!.click());
    await act(async () => button("saveAndRestart")!.click());
    expect(p.onSaveAndRestart).toHaveBeenCalledOnce();
    expect(mocks.setBadge).not.toHaveBeenCalled();
  });

  it("keeps the dialog open when applying the initials fails", async () => {
    mocks.setBadge.mockResolvedValue({ ok: false, error: { code: "x", message: "boom" } });
    const p = props();
    await act(async () => root.render(<ActorConfigModal {...p} />));
    await act(async () => button("fixture pending badge")!.click());
    await act(async () => button("common:save")!.click());
    expect(mocks.setBadge).toHaveBeenCalledOnce();
    expect(p.onCancel).not.toHaveBeenCalled();
  });
});
