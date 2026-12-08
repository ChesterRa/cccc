// @vitest-environment happy-dom
import { act, useEffect, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useGroupStore, useUIStore } from "../../stores";
import { finishWorkspaceNavigation, setWorkspaceDirty } from "../../stores/workspaceNavigation";
import type { GroupMeta } from "../../types";
import { GROUP_TERMINAL_TAB } from "./groupTerminalAccess";
import { useGroupTerminalStore } from "./groupTerminalStore";
import { usePendingGroupTerminal } from "./usePendingGroupTerminal";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let open: ReturnType<typeof usePendingGroupTerminal> = () => undefined;

// Stands in for App: selecting a Group resets the active tab, as useAppGroupLifecycle does,
// in a hook called before the one under test. Like App.showLocalGroup, showing accepts any ID.
function Harness({ reachable }: { reachable: boolean }) {
  const [shown, setShown] = useState("g1");
  useEffect(() => {
    useUIStore.getState().setActiveTab("chat");
  }, [shown]);
  open = usePendingGroupTerminal(shown, (groupId) => {
    if (reachable) setShown(groupId);
  });
  return null;
}

const initialGroups = useGroupStore.getState();
let host: HTMLDivElement;
let root: Root;
const editor = Symbol("editor");

beforeEach(async () => {
  useUIStore.setState({ activeTab: "chat", chatSessions: {} });
  useGroupStore.setState({ groups: [{ group_id: "g1" }, { group_id: "g2" }] as GroupMeta[] });
  useGroupTerminalStore.setState({ byGroup: {} });
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  setWorkspaceDirty(editor, false);
  await act(async () => root.unmount());
  host.remove();
  useGroupStore.setState(initialGroups, true);
});

const prepared = (groupId: string) => useGroupTerminalStore.getState().byGroup[groupId]?.prepared;

it("opens the other Group's terminal with the command, after the Group change", async () => {
  await act(async () => root.render(<Harness reachable />));
  const leave = vi.fn();
  await act(async () => open("g2", "npm run release", leave));
  expect(leave).toHaveBeenCalledTimes(1);
  expect(prepared("g2")).toBe("npm run release");
  expect(useUIStore.getState().activeTab).toBe(GROUP_TERMINAL_TAB);
});

it("leaves everything as it was when navigation is cancelled over unsaved edits", async () => {
  await act(async () => root.render(<Harness reachable />));
  setWorkspaceDirty(editor, true);
  const leave = vi.fn();
  await act(async () => open("g2", "npm run release", leave));
  await act(async () => finishWorkspaceNavigation(false));
  expect(leave).not.toHaveBeenCalled();
  expect(prepared("g2")).toBeUndefined();
  expect(useUIStore.getState().activeTab).toBe("chat");
});

it("stops when the target Group is removed while navigation waits", async () => {
  await act(async () => root.render(<Harness reachable />));
  setWorkspaceDirty(editor, true);
  const leave = vi.fn();
  await act(async () => open("g2", "npm run release", leave));
  useGroupStore.setState({ groups: [{ group_id: "g1" }] as GroupMeta[] });
  await act(async () => finishWorkspaceNavigation(true));
  expect(leave).not.toHaveBeenCalled();
  expect(prepared("g2")).toBeUndefined();
  expect(useUIStore.getState().activeTab).toBe("chat");
});

it("places nothing when a listed Group cannot be shown", async () => {
  await act(async () => root.render(<Harness reachable={false} />));
  await act(async () => open("g2", "ls"));
  expect(prepared("g2")).toBeUndefined();
  expect(useUIStore.getState().activeTab).toBe("chat");
});
