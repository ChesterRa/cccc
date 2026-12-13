// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import * as api from "../../services/api";
import { useGroupStore, useModalStore, useUIStore } from "../../stores";
import i18n, { i18nReady } from "../../i18n";
import type { Actor } from "../../types";
import { useAppModalActorActions } from "./useAppModalActorActions";

const actor: Actor = {
  id: "claude",
  title: "Claude",
  runtime: "claude",
  command: ["claude"],
  running: true,
};
const broken = "Check the record.\n## Next steps\nReport to the lead.";

afterEach(() => {
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

async function withActions(
  overrides: Partial<Parameters<typeof useAppModalActorActions>[0]>,
  run: (actions: ReturnType<typeof useAppModalActorActions>) => Promise<void>,
) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("confirm", () => true);
  await i18nReady;
  const originalGroup = useGroupStore.getState();
  const originalUI = useUIStore.getState();
  const originalModal = useModalStore.getState();
  useGroupStore.setState({ selectedGroupId: "g", actors: [actor], groups: [{ group_id: "g" }] });
  vi.spyOn(api, "fetchGroupPrompts").mockResolvedValue({
    ok: true,
    result: {
      help: { kind: "help", source: "builtin", filename: "help.md", content: "" },
      preamble: { kind: "preamble", source: "builtin", filename: "preamble.md", content: "" },
    },
  });
  const args: Parameters<typeof useAppModalActorActions>[0] = {
    selectedGroupId: "g",
    actors: [actor],
    runtimes: [],
    runtimeDetectionStatus: "ready",
    busy: "",
    setBusy: useUIStore.getState().setBusy,
    showError: vi.fn(),
    showNotice: vi.fn(),
    addActorModalOpen: false,
    editingActor: actor,
    setEditingActor: vi.fn(),
    closeModal: vi.fn(),
    refreshActors: vi.fn(),
    editActorRuntime: "claude",
    editActorCommand: "claude",
    editActorTitle: "Renamed Claude",
    editActorNotes: "",
    editActorCapabilityAutoloadText: "",
    setEditActorNotes: vi.fn(),
    newActorId: "writer",
    newActorRole: "peer",
    newActorRuntime: "claude",
    newActorCommand: "claude",
    newActorUseDefaultCommand: true,
    newActorSecretsSetText: "",
    newActorCapabilityAutoloadText: "",
    newActorNotes: "",
    newActorUseProfile: false,
    newActorProfileId: "",
    setAddActorError: vi.fn(),
    resetAddActorForm: vi.fn(),
    t: i18n.getFixedT("en", ["actors", "chat", "modals"]),
    ...overrides,
  };
  let actions!: ReturnType<typeof useAppModalActorActions>;
  function Probe() {
    actions = useAppModalActorActions(args);
    return null;
  }
  const root = createRoot(document.createElement("div"));
  try {
    await act(async () => root.render(<Probe />));
    await act(async () => run(actions));
  } finally {
    await act(async () => root.unmount());
    useGroupStore.setState(originalGroup, true);
    useUIStore.setState(originalUI, true);
    useModalStore.setState(originalModal, true);
  }
  return args;
}

const message = () => i18n.getFixedT("en", "actors")("actorNotesSectionBreak");

it("rejects such a note before saving or restarting the edited member", async () => {
  const update = vi.spyOn(api, "updateActor");
  const restart = vi.spyOn(api, "restartActor");
  const savePrompt = vi.spyOn(api, "updateGroupPrompt");
  let failure: unknown;
  await withActions({ editActorNotes: broken }, async (actions) => {
    try {
      await actions.handleSaveEditActorAndRestart({
        mode: "custom",
        setVars: {},
        unsetKeys: [],
        clear: false,
        capabilityAutoload: [],
      });
    } catch (error) {
      failure = error;
    }
  });
  expect(failure).toEqual(new Error(message()));
  expect(update).not.toHaveBeenCalled();
  expect(restart).not.toHaveBeenCalled();
  expect(savePrompt).not.toHaveBeenCalled();
});

it("rejects such a note before creating the member", async () => {
  const add = vi.spyOn(api, "addActor");
  let created: boolean | undefined;
  const args = await withActions({ newActorNotes: broken, editingActor: null }, async (actions) => {
    created = await actions.handleAddActor();
  });
  expect(created).toBe(false);
  expect(args.setAddActorError).toHaveBeenCalledWith(message());
  expect(add).not.toHaveBeenCalled();
});

it("keeps an indented sample line as typed when it saves the note", async () => {
  vi.spyOn(api, "updateActor").mockResolvedValue({ ok: true, result: {} });
  const savePrompt = vi
    .spyOn(api, "updateGroupPrompt")
    .mockResolvedValue({ ok: true, result: {} } as Awaited<
      ReturnType<typeof api.updateGroupPrompt>
    >);
  await withActions({ editActorNotes: " ## sample heading\nkept" }, async (actions) => {
    await actions.handleSaveEditActorOnly({
      mode: "custom",
      setVars: {},
      unsetKeys: [],
      clear: false,
      capabilityAutoload: [],
    });
  });
  expect(savePrompt).toHaveBeenCalledWith(
    "g",
    "help",
    "## @actor: claude\n\n ## sample heading\nkept\n",
    { editorMode: "structured", changedBlocks: ["actor:claude"] },
  );
});
