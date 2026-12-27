// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { PendingSummaryContext } from "../../features/pendingReplies/context";
import { useGroupStore } from "../../stores/useGroupStore";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta } from "../../types";
import { GroupSidebar, type GroupSidebarProps } from "./GroupSidebar";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, opts?: { instance?: string }) =>
      opts?.instance ? key + " " + opts.instance : key,
    i18n: { language: "en" },
  }),
}));

const noop = () => {};
const sidebar: GroupSidebarProps = {
  orderedGroups: [
    { group_id: "working", title: "Working" },
    { group_id: "archived", title: "Archived group" },
  ] as GroupMeta[],
  archivedGroupIds: ["archived"],
  selectedGroupId: "working",
  isOpen: true,
  isCollapsed: false,
  sidebarWidth: 248,
  isDark: false,
  readOnly: true,
  onSelectGroup: noop,
  onClose: noop,
  onToggleCollapse: noop,
  onResizeWidth: noop,
  onReorderSection: noop,
  onArchiveGroup: noop,
  onRestoreGroup: noop,
};
const context = {
  summaries: {
    working: { state: "fresh" as const, pending: 2 },
    archived: { state: "fresh" as const, pending: 1 },
  },
  refresh: noop,
};

afterEach(() => {
  useUIStore.setState({ showPendingPrompts: true });
  localStorage.removeItem("cccc-pending-prompts");
});

it("offers a first Group only when the list is known to be empty", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement("div");
  const root = createRoot(host);
  const original = useGroupStore.getState();
  try {
    useGroupStore.setState({ groupsLoaded: false, initialGroupsFailed: false });
    await act(async () => {
      root.render(
        <GroupSidebar
          {...sidebar}
          orderedGroups={[]}
          selectedGroupId=""
          readOnly={false}
          onCreateGroup={noop}
        />,
      );
    });
    expect(host.querySelector("[data-create-first-group]")).toBeNull();
    expect(host.textContent).not.toContain("noGroupsYet");
    await act(async () => useGroupStore.setState({ initialGroupsFailed: true }));
    expect(host.textContent).toContain("chat:notifications.groupsUnavailable");
    expect(host.querySelector("[data-create-first-group]")).toBeNull();
    await act(async () => useGroupStore.getState().setGroups([]));
    expect(host.querySelector("[data-create-first-group]")).not.toBeNull();
    expect(host.textContent).toContain("noGroupsYet");
    expect(host.textContent).not.toContain("chat:notifications.groupsUnavailable");
  } finally {
    await act(async () => root.unmount());
    useGroupStore.setState(original, true);
  }
});

it("offers the list of every Group's requests with the total, expanded and collapsed", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onOpen = vi.fn();
  const render = (props: Partial<GroupSidebarProps>) =>
    act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={context}>
          <GroupSidebar {...sidebar} {...props} />
        </PendingSummaryContext.Provider>,
      ),
    );
  const expand = () =>
    host.querySelector<HTMLButtonElement>('button[aria-label^="expandSidebar"]')!;
  try {
    await render({ pendingInbox: { active: false, onOpen } });
    const row = host.querySelector('[data-sidebar-pending-inbox=""]')!;
    expect(row.textContent).toContain("pendingInbox");
    expect(row.querySelector("[data-pending-state]")?.textContent).toContain("3");
    const entry = row.querySelector("button")!;
    expect(entry.getAttribute("aria-current")).toBeNull();
    await act(async () => entry.click());
    expect(onOpen).toHaveBeenCalledTimes(1);
    await render({ pendingInbox: { active: true, onOpen } });
    expect(
      host.querySelector('[data-sidebar-pending-inbox=""] button')!.getAttribute("aria-current"),
    ).toBe("page");

    // Collapsed, the total moves from the expand button to the entry.
    await render({ isCollapsed: true, pendingInbox: { active: false, onOpen } });
    const rail = host.querySelector<HTMLButtonElement>('[data-sidebar-pending-inbox="collapsed"]')!;
    expect(rail.querySelector("[data-pending-state]")?.textContent).toContain("3");
    expect(rail.getAttribute("aria-label")).toContain("pendingInbox");
    expect(expand().querySelector("[data-pending-state]")).toBeNull();
    expect(expand().getAttribute("aria-label")).toBe("expandSidebar");
    await act(async () => rail.click());
    expect(onOpen).toHaveBeenCalledTimes(2);

    // Without the entry, the expand button keeps the total.
    await render({ isCollapsed: true });
    expect(host.querySelector("[data-sidebar-pending-inbox]")).toBeNull();
    expect(expand().querySelector("[data-pending-state]")).not.toBeNull();

    // With the indicators turned off there is no entry.
    useUIStore.getState().setShowPendingPrompts(false);
    await render({ pendingInbox: { active: false, onOpen } });
    expect(host.querySelector("[data-sidebar-pending-inbox]")).toBeNull();
    await render({ isCollapsed: true, pendingInbox: { active: false, onOpen } });
    expect(host.querySelector("[data-sidebar-pending-inbox]")).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
