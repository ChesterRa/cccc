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
// Escape, the close key and a click outside all arrive as the frame's onClose.
vi.mock("./ModalFrame", () => ({
  ModalFrame: ({
    children,
    footerActions,
    onClose,
  }: {
    children: ReactNode;
    footerActions: ReactNode;
    onClose: () => void;
  }) => (
    <div>
      <button type="button" data-frame-close onClick={onClose} />
      {children}
      {footerActions}
    </div>
  ),
}));
import { ActorConfigModal, type EditActorConfigProps } from "./ActorConfigModal";

describe("Leaving the Agent editor with typed notes", () => {
  const host = document.createElement("div");
  let root: ReturnType<typeof createRoot>;
  const confirm = vi.fn(() => false);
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
    actorNotes: "Review every change.",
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
    ...overrides,
  });
  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    confirm.mockReset().mockReturnValue(false);
    vi.stubGlobal("confirm", confirm);
    document.body.append(host);
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  });
  const show = (p: EditActorConfigProps) =>
    act(async () => root.render(<ActorConfigModal {...p} />));
  const leave = () =>
    act(async () => host.querySelector<HTMLButtonElement>("[data-frame-close]")!.click());

  it("asks once the notes differ, and stays open with them on a no", async () => {
    const p = props();
    await show(p);
    await show({ ...p, actorNotes: "Review every change, and say what you did not check." });
    await leave();
    expect(confirm).toHaveBeenCalledExactlyOnceWith("actorNotesDiscardConfirm");
    expect(p.onCancel).not.toHaveBeenCalled();

    confirm.mockReturnValue(true);
    await leave();
    expect(p.onCancel).toHaveBeenCalledOnce();
  });

  it("does not ask when the notes were not touched", async () => {
    const p = props();
    await show(p);
    await show({ ...p, title: "Iron", runtime: "claude" });
    await leave();
    expect(confirm).not.toHaveBeenCalled();
    expect(p.onCancel).toHaveBeenCalledOnce();
  });

  it("says what runs now and what the next start uses, only while they differ", async () => {
    const line = () => host.querySelector("[data-running-next-start]");
    const running = { ...savedActor, runtime: "codex", effective_runtime: "claude", running: true };
    await show(props({ savedActor: running as Actor }));
    expect(line()?.textContent).toBe("runningNextStart");
    // Stopped, or running what is saved: there is nothing to tell apart.
    await show(props({ savedActor: { ...running, running: false } as Actor }));
    expect(line()).toBeNull();
    await show(props({ savedActor: { ...running, runtime: "claude" } as Actor }));
    expect(line()).toBeNull();
  });

  it("does not ask while a save is running", async () => {
    const p = props();
    await show(p);
    await show({ ...p, actorNotes: "Typed, and being saved.", busy: "actor-update" });
    await leave();
    expect(confirm).not.toHaveBeenCalled();
    expect(p.onCancel).not.toHaveBeenCalled();
  });
});
