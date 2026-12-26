// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { GroupSidebarItem } from "../../components/layout/GroupSidebarItem";
import { MobileSidebarKey } from "../../components/layout/MobileSidebarKey";
import { SidePanelHeader } from "../../components/layout/SidePanelHeader";
import { PhoneFilePendingIndicator } from "./PendingIndicator";
import type { GroupMeta } from "../../types";
import { useGroupStore } from "../../stores/useGroupStore";
import { useUIStore } from "../../stores/useUIStore";
import { PendingSummaryContext } from "./context";
import type { Summary } from "./usePendingSummary";

it("keeps the phone's waiting count on the way back from a full-screen file", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  const root = createRoot(host);
  const back = vi.fn();
  const { isSmallScreen, showPendingPrompts } = useUIStore.getState();
  const render = (pending: number) =>
    act(async () =>
      root.render(
        <PendingSummaryContext.Provider
          value={{
            summaries: {
              first: { state: "fresh", pending: 0 },
              other: { state: "fresh", pending },
            },
            refresh: vi.fn(),
          }}
        >
          <SidePanelHeader
            title="Files"
            closeLabel="Close"
            onClose={back}
            closeBadge={<PhoneFilePendingIndicator />}
          />
        </PendingSummaryContext.Provider>,
      ),
    );
  const badge = () => host.querySelector<HTMLElement>("button [data-pending-state]");
  try {
    useUIStore.setState({ isSmallScreen: true, showPendingPrompts: true });
    await render(0);
    expect(badge()).toBeNull();
    await render(2);
    expect(badge()?.textContent).toBe("2");
    expect(back).not.toHaveBeenCalled();
    badge()!.click();
    expect(back).toHaveBeenCalledOnce();
    await act(async () => useUIStore.setState({ showPendingPrompts: false }));
    expect(badge()).toBeNull();
    await act(async () => useUIStore.setState({ showPendingPrompts: true, isSmallScreen: false }));
    expect(badge()).toBeNull();
  } finally {
    await act(async () => root.unmount());
    useUIStore.setState({ isSmallScreen, showPendingPrompts });
  }
});

it("shows the count on the Group's row without adding a separate control", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const select = vi.fn();
  try {
    await act(async () =>
      root.render(
        <PendingSummaryContext.Provider
          value={{ summaries: { g: { state: "fresh", pending: 2 } }, refresh: () => {} }}
        >
          <GroupSidebarItem
            group={{ group_id: "g", title: "Alpha" } as GroupMeta}
            isActive={false}
            isCollapsed={false}
            onSelect={select}
          />
        </PendingSummaryContext.Provider>,
      ),
    );
    const badge = host.querySelector<HTMLElement>("[data-pending-state]")!;
    const groupButton = host.querySelector("[data-sidebar-group-name]")?.closest("button");
    expect(groupButton).not.toBeNull();
    expect(badge.textContent).toBe("2");
    expect(badge.closest("button")).toBe(groupButton);
    await act(async () => badge.click());
    expect(select).toHaveBeenCalledOnce();
    await act(async () =>
      root.render(
        <GroupSidebarItem
          group={{ group_id: "g" } as GroupMeta}
          isActive={false}
          isCollapsed={false}
          onSelect={select}
        />,
      ),
    );
    expect(host.querySelector("[data-pending-state]")).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("tells the user when the running daemon cannot count waiting replies", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const summary = { state: "unknown" as const, pending: null, daemonUnsupported: true };
  try {
    await act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={{ summaries: { g: summary }, refresh: () => {} }}>
          <GroupSidebarItem
            group={{ group_id: "g", title: "Alpha" } as GroupMeta}
            isActive={false}
            isCollapsed={false}
            onSelect={vi.fn()}
          />
        </PendingSummaryContext.Provider>,
      ),
    );
    const badge = host.querySelector("[data-pending-state]")!;
    expect(badge.textContent).toBe("?");
    expect(badge.getAttribute("aria-label")).toMatch(
      /(pendingRepliesDaemonUnsupported|not supported by the running CCCC daemon)/,
    );
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("hides the Group count in both sidebar layouts when prompts are off", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const select = vi.fn();
  const summary: Summary = { state: "fresh", pending: 2 };
  const render = async (collapsed: boolean) =>
    act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={{ summaries: { g: summary }, refresh: () => {} }}>
          <GroupSidebarItem
            group={{ group_id: "g", title: "Alpha" } as GroupMeta}
            isActive={false}
            isCollapsed={collapsed}
            onSelect={select}
          />
        </PendingSummaryContext.Provider>,
      ),
    );
  try {
    useUIStore.setState({ showPendingPrompts: true });
    await render(false);
    expect(host.querySelector("[data-pending-state]")?.textContent).toBe("2");
    await act(async () => useUIStore.getState().setShowPendingPrompts(false));
    expect(host.querySelector("[data-pending-state]")).toBeNull();
    await render(true);
    const group = host.querySelector<HTMLButtonElement>('button[aria-label="Alpha"]')!;
    expect(group).toBeTruthy();
    expect(group.querySelector("[data-pending-state]")).toBeNull();
    await act(async () => group.click());
    expect(select).toHaveBeenCalledOnce();
    await act(async () => useUIStore.getState().setShowPendingPrompts(true));
    expect(group.querySelector("[data-pending-state]")?.textContent).toBe("2");
  } finally {
    await act(async () => root.unmount());
    useUIStore.setState({ showPendingPrompts: true });
    localStorage.removeItem("cccc-pending-prompts");
    host.remove();
  }
});

it("uses subdued badges and truthful labels for Chet-handled and unknown unattended items", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () =>
      root.render(
        <PendingSummaryContext.Provider
          value={{
            summaries: {
              gChet: {
                state: "fresh",
                pending: 2,
                unattended: { state: "fresh", needsUser: 0, withChet: 2, unknown: 0 },
              },
              gUnknown: {
                state: "fresh",
                pending: 1,
                unattended: { state: "unknown", needsUser: null, withChet: null, unknown: null },
              },
            },
            refresh: () => {},
          }}
        >
          <GroupSidebarItem
            group={{ group_id: "gChet", title: "Queued" } as GroupMeta}
            isActive={false}
            isCollapsed={true}
            onSelect={vi.fn()}
          />
          <GroupSidebarItem
            group={{ group_id: "gUnknown", title: "Uncertain" } as GroupMeta}
            isActive={false}
            isCollapsed={false}
            onSelect={vi.fn()}
          />
        </PendingSummaryContext.Provider>,
      ),
    );
    const chetBadge = host.querySelector('[data-pending-tone="chet"]')!;
    expect(chetBadge.textContent).toBe("2");
    expect(chetBadge.className).not.toContain("bg-[var(--color-accent-primary)]");
    const collapsedRow = host.querySelector<HTMLButtonElement>('button[aria-label^="Queued · "]')!;
    expect(collapsedRow.getAttribute("aria-label")).toMatch(
      /(pendingRepliesWithChet|Chet handling: 2)/,
    );
    expect(collapsedRow.getAttribute("aria-label")).not.toContain("Waiting for your reply");

    const unknownBadge = host.querySelector('[data-pending-tone="unknown"]')!;
    expect(unknownBadge.textContent).toBe("?");
    expect(unknownBadge.className).not.toContain("bg-[var(--color-accent-primary)]");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("puts a dot where the count would be, for a Group with something new to read", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  const root = createRoot(host);
  const { showPendingPrompts } = useUIStore.getState();
  const { archivedGroupIds, selectedGroupId } = useGroupStore.getState();
  const render = (summaries: Record<string, Summary>) =>
    act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={{ summaries, refresh: vi.fn() }}>
          <GroupSidebarItem
            group={{ group_id: "g1", title: "Cafe" } as GroupMeta}
            isActive={false}
            isCollapsed
            onSelect={vi.fn()}
          />
          <MobileSidebarKey onOpenSidebar={vi.fn()} pending={null} />
        </PendingSummaryContext.Provider>,
      ),
    );
  const dots = () => host.querySelectorAll("[data-group-news]").length;
  const labels = () =>
    [...host.querySelectorAll("button")].map((key) => key.getAttribute("aria-label") ?? "");
  const fresh = (pending: number, newMessageId: string | null): Record<string, Summary> => ({
    g1: { state: "fresh", pending, newMessageId },
  });
  try {
    useUIStore.setState({ showPendingPrompts: true });
    useGroupStore.setState({ archivedGroupIds: [], selectedGroupId: "g2" });
    await render(fresh(0, null));
    expect(dots()).toBe(0);
    await render(fresh(0, "m1"));
    expect(dots()).toBe(2);
    expect(labels().filter((label) => label.includes("newMessageForYou"))).toHaveLength(2);
    // A question to answer says more than the dot, so its number stands alone on the row.
    await render(fresh(2, "m1"));
    expect(host.querySelectorAll("[data-pending-state]")).toHaveLength(1);
    expect(dots()).toBe(1);
    // The waiting list or another computer can cover the open Group, so the menu counts it too.
    await act(async () => useGroupStore.setState({ selectedGroupId: "g1" }));
    await render(fresh(0, "m1"));
    expect(dots()).toBe(2);
    await act(async () => useGroupStore.setState({ archivedGroupIds: ["g1"] }));
    expect(dots()).toBe(0);
    await act(async () => useGroupStore.setState({ archivedGroupIds: [] }));
    await act(async () => useUIStore.setState({ showPendingPrompts: false }));
    expect(dots()).toBe(0);
  } finally {
    await act(async () => root.unmount());
    useUIStore.setState({ showPendingPrompts });
    useGroupStore.setState({ archivedGroupIds, selectedGroupId });
  }
});
