// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { Actor, GroupDoc } from "../types";

const t = vi.hoisted(() => (key: string) => key);
vi.mock("react-i18next", async (original) => ({
  ...(await original<typeof import("react-i18next")>()),
  useTranslation: () => ({ t }),
}));
vi.mock("../services/api", () => ({
  fetchGroupPrompts: async () => ({ ok: true, result: { help: { content: "" } } }),
  listActorProfiles: async () => ({ ok: true, result: { profiles: [] } }),
  fetchActorPrivateEnvKeys: async () => ({ ok: true, result: { keys: [] } }),
}));
// The editor is reduced to what AppModals tells it about Make Foreman.
vi.mock("./modals/ActorConfigModal", () => ({
  ActorConfigModal: ({
    mode,
    isOpen,
    groupRole,
    onSetForeman,
    setForemanBlockedReason,
  }: {
    mode: string;
    isOpen: boolean;
    groupRole?: string;
    onSetForeman?: () => Promise<void>;
    setForemanBlockedReason?: string;
  }) =>
    mode === "edit" && isOpen ? (
      <div
        data-editor
        data-role={groupRole}
        data-offered={onSetForeman ? "yes" : "no"}
        data-blocked={setForemanBlockedReason ?? ""}
      />
    ) : null,
}));
vi.mock("./layout/MobileMenuSheet", () => ({ MobileMenuSheet: () => null }));
vi.mock("./modals/CreateGroupModal", () => ({ CreateGroupModal: () => null }));
vi.mock("./modals/GroupEditModal", () => ({ GroupEditModal: () => null }));
vi.mock("./modals/InboxModal", () => ({ InboxModal: () => null }));
vi.mock("./presentation/PresentationPinModal", () => ({ PresentationPinModal: () => null }));
vi.mock("./modals/RelayMessageModal", () => ({ RelayMessageModal: () => null }));
vi.mock("./modals/RecipientsModal", () => ({ RecipientsModal: () => null }));
import { AppModals } from "./AppModals";
import { useGroupStore, useModalStore, useUIStore } from "../stores";
import { useWorkspaceNavigation } from "../stores/workspaceNavigation";

const member = (id: string, role: string, running?: boolean, enabled = true): Actor => ({
  id,
  generation: `${id}-1`,
  role,
  runtime: "codex",
  enabled,
  ...(running === undefined ? {} : { running }),
});
const stoppedGroup = { group_id: "g_a", title: "Fixture", state: "stopped", running: false };

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useModalStore.setState({ editingActor: member("iron", "peer", false) });
  useUIStore.setState({ activeTab: "chat", chatSessions: {}, busy: "", isSmallScreen: true });
  useWorkspaceNavigation.setState({ owners: new Set(), pending: null });
  useGroupStore.setState({
    selectedGroupId: "g_a",
    groups: [],
    groupDoc: stoppedGroup as GroupDoc,
    actors: [member("lead", "foreman", false), member("iron", "peer", false)],
    refreshActors: vi.fn(async () => {}),
    runtimes: [],
    runtimeDetectionStatus: "ready",
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () =>
    root.render(
      <AppModals
        codexVoice={{} as React.ComponentProps<typeof AppModals>["codexVoice"]}
        isDark={false}
        theme="light"
        textScale={100}
        ccccHome="/fixture-only"
        composerRef={createRef()}
        onStartReply={vi.fn()}
        onNativeActorCreated={vi.fn()}
        onThemeChange={vi.fn()}
        onTextScaleChange={vi.fn()}
        onDeleteGroup={vi.fn()}
        fetchContext={vi.fn()}
        canManageGroups
      />,
    ),
  );
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

const editor = () => host.querySelector<HTMLElement>("[data-editor]")!;
const roster = (actors: Actor[]) => act(async () => useGroupStore.setState({ actors }));

it("offers Make Foreman once the stopped Group's members are all seen stopped", () => {
  expect(editor().dataset.offered).toBe("yes");
  expect(editor().dataset.blocked).toBe("");
});

it("does not act for a member removed and added again under the same ID", async () => {
  await roster([
    member("lead", "foreman", false),
    { ...member("iron", "peer", false), generation: "iron-2" },
  ]);
  expect(editor().dataset.offered).toBe("no");
});

it("waits for a disabled member whose terminal still runs", async () => {
  await roster([
    member("lead", "foreman", false),
    member("iron", "peer", false),
    member("idle", "peer", true, false),
  ]);
  expect(editor().dataset.blocked).toBe("actors:setForemanStopFirst");
});

it("waits while a member's state is not known", async () => {
  await roster([member("lead", "foreman", false), member("iron", "peer")]);
  expect(editor().dataset.blocked).toBe("actors:setForemanStopFirst");
});

it("follows the current member list after another window changes the Foreman", async () => {
  expect(editor().dataset.role).toBe("peer");
  await roster([member("iron", "foreman", false), member("lead", "peer", false)]);
  expect(editor().dataset.role).toBe("foreman");
});
