// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { GroupMeta } from "../../types";
import { GroupSidebar } from "./GroupSidebar";
import { GroupSidebarSectionHeader } from "./GroupSidebarSectionHeader";
import { GroupSidebarItem } from "./GroupSidebarItem";
import { BRAND_CARD_CLOSE_DELAY_MS, SidebarBrandName } from "./SidebarBrandName";

describe("GroupSidebarItem mobile actions", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("keeps the menu visible and isolates its action from group selection", async () => {
    const onMenuAction = vi.fn();
    const onSelect = vi.fn();
    await act(async () =>
      root.render(
        <GroupSidebarItem
          group={{ group_id: "g_alpha", title: "Alpha" } as GroupMeta}
          isActive
          isCollapsed={false}
          menuActionLabel="Archive"
          menuAriaLabel="Actions · Alpha"
          onMenuAction={onMenuAction}
          onSelect={onSelect}
        />,
      ),
    );

    const trigger = host.querySelector<HTMLButtonElement>('button[aria-label="Actions · Alpha"]');
    expect(trigger).not.toBeNull();
    expect(trigger?.getAttribute("aria-haspopup")).toBe("menu");
    expect(trigger?.getAttribute("aria-expanded")).toBe("false");
    expect(host.querySelector('[role="button"]')?.getAttribute("aria-current")).toBe("page");
    expect(host.querySelector('[aria-label^="Reorder"]')).toBeNull();
    // The row has no trailing status column; stopped/offline rows show the name alone.
    const row = host.querySelector('[role="button"]')!;
    expect(row.querySelector("[data-sidebar-group-name]")?.textContent).toBe("Alpha");
    expect(row.querySelector(".lcd-group-symbol")).toBeNull();
    expect(row.querySelector("[data-sidebar-group-subline]")).toBeNull();
    expect(host.querySelector("[data-group-pending-slot]")?.className).toContain("empty:hidden");

    await act(async () => trigger?.click());
    expect(trigger?.getAttribute("aria-expanded")).toBe("true");
    const action = document.querySelector<HTMLButtonElement>('[role="menuitem"]');
    expect(action?.textContent).toBe("Archive");

    await act(async () => action?.click());
    expect(onMenuAction).toHaveBeenCalledOnce();
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("renders quiet sub-lines for started, paused and unknown rows and keeps stopped/offline single-line", async () => {
    const cases: Array<{
      group: GroupMeta;
      expectedStatus: string;
      expectedTitle: string;
      expectedSubline: string | null;
      isActive: boolean;
    }> = [
      {
        group: {
          group_id: "g_run_count",
          title: "RunGroup",
          running: true,
          state: "active",
          runtime_status: {
            lifecycle_state: "active",
            runtime_running: true,
            running_actor_count: 3,
          },
        } as GroupMeta,
        expectedStatus: "run",
        expectedTitle: "RunGroup · statusRunning",
        expectedSubline: "sidebarStatusRunning",
        isActive: true,
      },
      {
        group: {
          group_id: "g_run_error",
          title: "ErrorGroup",
          running: true,
          state: "active",
          runtime_status: {
            lifecycle_state: "active",
            runtime_running: true,
            running_actor_count: 2,
            error_actor_count: 1,
          },
        } as GroupMeta,
        expectedStatus: "run",
        expectedTitle: "ErrorGroup · statusRunning",
        expectedSubline: "sidebarStatusRunning · sidebarStatusErrors",
        isActive: false,
      },
      {
        group: {
          group_id: "g_run_nocount",
          title: "RunNoCount",
          running: true,
          state: "active",
        } as GroupMeta,
        expectedStatus: "run",
        expectedTitle: "RunNoCount · statusRunning",
        expectedSubline: "statusRunning",
        isActive: false,
      },
      {
        group: {
          group_id: "g_idle_count",
          title: "IdleGroup",
          running: true,
          state: "idle",
          runtime_status: {
            lifecycle_state: "idle",
            runtime_running: true,
            running_actor_count: 2,
          },
        } as GroupMeta,
        expectedStatus: "idle",
        expectedTitle: "IdleGroup · statusIdle",
        expectedSubline: "sidebarStatusIdle",
        isActive: false,
      },
      {
        group: {
          group_id: "g_idle_nocount",
          title: "IdleNoCount",
          running: true,
          state: "idle",
        } as GroupMeta,
        expectedStatus: "idle",
        expectedTitle: "IdleNoCount · statusIdle",
        expectedSubline: "statusIdle",
        isActive: false,
      },
      {
        group: {
          group_id: "g_paused",
          title: "PausedGroup",
          running: true,
          state: "paused",
        } as GroupMeta,
        expectedStatus: "paused",
        expectedTitle: "PausedGroup · statusPaused",
        expectedSubline: "statusPaused",
        isActive: true,
      },
      {
        group: {
          group_id: "g_stop",
          title: "StoppedGroup",
          running: false,
          state: "stopped",
        } as GroupMeta,
        expectedStatus: "stop",
        expectedTitle: "StoppedGroup · statusStopped",
        expectedSubline: null,
        isActive: false,
      },
      {
        group: {
          group_id: "g_off",
          title: "OfflineGroup",
          running: false,
          state: "active",
        } as GroupMeta,
        expectedStatus: "offline",
        expectedTitle: "OfflineGroup · statusOffline",
        expectedSubline: null,
        isActive: false,
      },
      {
        group: {
          group_id: "g_unk",
          title: "UnknownGroup",
          runtime_status: { lifecycle_state: "active", available: false },
        } as GroupMeta,
        expectedStatus: "unknown",
        expectedTitle: "UnknownGroup · statusUnknown",
        expectedSubline: "statusUnknown",
        isActive: false,
      },
    ];

    for (const item of cases) {
      await act(async () =>
        root.render(
          <GroupSidebarItem
            group={item.group}
            isActive={item.isActive}
            isCollapsed={false}
            onSelect={vi.fn()}
          />,
        ),
      );
      const row = host.querySelector<HTMLElement>("[data-sidebar-group-row]")!;
      const button = host.querySelector<HTMLButtonElement>('button[role="button"]')!;
      const name = host.querySelector<HTMLElement>("[data-sidebar-group-name]")!;
      const subline = host.querySelector<HTMLElement>("[data-sidebar-group-subline]");
      expect(row.getAttribute("data-sidebar-group-status")).toBe(item.expectedStatus);
      expect(row.classList.contains("md:py-0")).toBe(true);
      expect(row.classList.contains("md:py-0.5")).toBe(false);
      expect(row.classList.contains("md:min-h-9")).toBe(true);
      expect(button.classList.contains("md:py-1.5")).toBe(true);
      expect(button.classList.contains("md:min-h-[2.125rem]")).toBe(true);
      expect(name.classList.contains("text-[0.9375rem]")).toBe(true);
      expect(name.classList.contains("leading-[1.3333]")).toBe(true);
      // The name may share its line with a call mark; the name/sub-line column keeps its gap.
      expect(name.closest(".flex-col")?.classList.contains("gap-0.5")).toBe(true);
      expect(row.querySelector(".lcd-group-symbol")).toBeNull();
      expect(button.getAttribute("title")).toBe(item.expectedTitle);
      expect(name.getAttribute("title")).toBe(item.expectedTitle);
      if (item.expectedSubline === null) {
        expect(subline).toBeNull();
      } else {
        expect(subline?.textContent).toBe(item.expectedSubline);
        expect(subline?.className).toContain("text-[0.6875rem]");
        expect(subline?.className).toContain("leading-[1.3]");
      }

      await act(async () =>
        root.render(
          <GroupSidebarItem
            group={item.group}
            isActive={item.isActive}
            isCollapsed
            onSelect={vi.fn()}
          />,
        ),
      );
      const collapsed = host.querySelector<HTMLButtonElement>(
        '[data-sidebar-group-row="collapsed"]',
      )!;
      expect(collapsed.getAttribute("data-sidebar-group-status")).toBe(item.expectedStatus);
      expect(collapsed.getAttribute("title")).toBe(item.expectedTitle);
      expect(collapsed.querySelector(".lcd-group-symbol")).toBeNull();
      expect(collapsed.querySelector("[data-sidebar-group-name]")?.textContent).toBe(
        item.group.title!.charAt(0).toUpperCase(),
      );
    }
  });
  it("marks the Group a realtime call talks to, beside its name and on its collapsed key", async () => {
    const { useVoiceTargetStore } = await import("../../stores/useVoiceTargetStore");
    const render = (isCollapsed: boolean) =>
      act(async () =>
        root.render(
          <GroupSidebarItem
            group={{ group_id: "g_alpha", title: "Alpha" } as GroupMeta}
            isActive={false}
            isCollapsed={isCollapsed}
            onSelect={vi.fn()}
          />,
        ),
      );
    try {
      await act(async () =>
        useVoiceTargetStore
          .getState()
          .setLive({ kind: "member", group_id: "g_alpha", actor_id: "dev" }),
      );
      await render(false);
      expect(host.querySelector("[data-voice-call-target]")).not.toBeNull();
      expect(host.querySelector('[role="button"]')?.getAttribute("title")).toContain(
        "chat:voiceCall.inCall",
      );
      await render(true);
      const key = host.querySelector<HTMLButtonElement>("[data-sidebar-group-row=collapsed]")!;
      expect(key.querySelector("[data-voice-call-target]")?.className).toContain("right-0.5");
      expect(key.getAttribute("aria-label")).toContain("chat:voiceCall.inCall");
      // Another Group's member, or no call, marks nothing here.
      await act(async () =>
        useVoiceTargetStore
          .getState()
          .setLive({ kind: "member", group_id: "g_beta", actor_id: "dev" }),
      );
      expect(host.querySelector("[data-voice-call-target]")).toBeNull();
    } finally {
      await act(async () => useVoiceTargetStore.getState().setLive(null));
    }
  });

  it("names the Group list for screen readers only and draws no empty row", async () => {
    await act(async () => root.render(<GroupSidebarSectionHeader />));
    // Only the hidden name: no row of padding above the list.
    expect([...host.children].map((child) => child.className)).toEqual(["sr-only"]);
    expect(host.textContent).toBe("workingGroups");
    await act(async () =>
      root.render(<GroupSidebarSectionHeader action={<button type="button">Connect</button>} />),
    );
    const named = [...host.querySelectorAll("*")].filter((node) =>
      [...node.childNodes].some(
        (child) => child.nodeType === 3 && child.textContent === "workingGroups",
      ),
    );
    expect(named.map((node) => node.className)).toEqual(["sr-only"]);
    expect(host.querySelector("button")?.textContent).toBe("Connect");
  });
});

describe("SidebarBrandName", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  const name = "workstation-with-a-long-name.local";
  // A closing card stays mounted for its fade-out, so only an open one counts.
  const details = () => document.querySelector('[data-brand-instance-info][data-state="open"]');
  // React derives enter and leave from over and out, as a browser reports them.
  const pointer = (type: string, pointerType: string, relatedTarget: Element | null = null) =>
    new PointerEvent(type, { bubbles: true, pointerType, relatedTarget });

  it("is plain text when there are no instance details", async () => {
    await act(async () => root.render(<SidebarBrandName productName="CCCC" />));
    expect(host.textContent).toBe("CCCC");
    expect(host.querySelector("button")).toBeNull();
  });

  it("shows the whole plain name on hover, since a long custom name is cut short", async () => {
    const name = "Shop Assistant Console";
    await act(async () => root.render(<SidebarBrandName productName={name} />));
    const shown = host.querySelector<HTMLElement>("[data-brand-name]");
    expect(shown?.classList.contains("truncate")).toBe(true);
    expect(shown?.title).toBe(name);
  });

  // Narrow headers fold the "New" label first (at 13rem) so the plain brand name stays
  // visible down to 10.5rem (covering the 200 px sidebar at 100% text). Below 10.5rem a
  // plain name gives way to the logo, while a name that opens the instance card stays
  // reachable as its only entry.
  it("keeps the name that opens the instance details in a narrow header", async () => {
    const narrowHide = "@max-[10.5rem]/brand:hidden";
    await act(async () => root.render(<SidebarBrandName productName="CCCC" />));
    expect(host.firstElementChild?.classList.contains(narrowHide)).toBe(true);
    await act(async () =>
      root.render(<SidebarBrandName productName="CCCC" instanceLabel={name} />),
    );
    expect(host.querySelector("[data-brand-name]")?.tagName).toBe("BUTTON");
    expect(host.firstElementChild?.classList.contains(narrowHide)).toBe(false);
  });

  it("folds the New button label at 13rem before hiding a plain brand name at 10.5rem", async () => {
    const noop = () => {};
    await act(async () =>
      root.render(
        <GroupSidebar
          orderedGroups={[{ group_id: "g_1", title: "Alpha" } as GroupMeta]}
          archivedGroupIds={[]}
          selectedGroupId="g_1"
          isOpen
          isCollapsed={false}
          sidebarWidth={200}
          isDark={false}
          onSelectGroup={noop}
          onCreateGroup={noop}
          onClose={noop}
          onToggleCollapse={noop}
          onResizeWidth={noop}
          onReorderSection={noop}
          onArchiveGroup={noop}
          onRestoreGroup={noop}
        />,
      ),
    );
    const brandContainer = host.querySelector('[class*="@container/brand"]');
    expect(brandContainer).not.toBeNull();
    const brandName = host.querySelector<HTMLElement>("[data-brand-name]");
    expect(brandName?.parentElement?.classList.contains("@max-[10.5rem]/brand:hidden")).toBe(true);
    expect(brandName?.parentElement?.parentElement?.className).toContain(
      "@max-[13rem]/brand:gap-2",
    );
    const newButton = host.querySelector<HTMLButtonElement>('button[aria-label="createNewGroup"]');
    expect(newButton).not.toBeNull();
    expect(newButton?.getAttribute("title")).toBe("createNewGroup");
    const newLabel = newButton?.querySelector("span");
    expect(newLabel?.textContent).toBe("newGroup");
    expect(newLabel?.classList.contains("@max-[13rem]/brand:hidden")).toBe(true);
  });

  it("shows the complete instance details while the pointer is over the name", async () => {
    await act(async () =>
      root.render(
        <SidebarBrandName
          productName="CCCC"
          instanceLabel={name}
          instanceOrigin="https://instance.example"
        />,
      ),
    );
    const trigger = host.querySelector<HTMLButtonElement>("[data-brand-name]")!;
    expect(trigger.textContent).toBe("CCCC");
    expect(details()).toBeNull();
    await act(async () => trigger.dispatchEvent(pointer("pointerover", "mouse", document.body)));
    expect(details()?.textContent).toContain(name);
    expect(details()?.textContent).toContain("https://instance.example");
    // Moving onto the card keeps it open, so its copy key can be reached.
    vi.useFakeTimers();
    try {
      const card = details() as HTMLElement;
      await act(async () => trigger.dispatchEvent(pointer("pointerout", "mouse", card)));
      await act(async () => card.dispatchEvent(pointer("pointerover", "mouse", trigger)));
      await act(async () => vi.advanceTimersByTime(BRAND_CARD_CLOSE_DELAY_MS * 2));
      expect(details()).not.toBeNull();
      // Leaving both closes it after the short delay.
      await act(async () => card.dispatchEvent(pointer("pointerout", "mouse", document.body)));
      expect(details()).not.toBeNull();
      await act(async () => vi.advanceTimersByTime(BRAND_CARD_CLOSE_DELAY_MS));
      expect(details()).toBeNull();
    } finally {
      vi.useRealTimers();
    }
  });

  it("copies the public address from the card", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
    await act(async () =>
      root.render(
        <SidebarBrandName
          productName="CCCC"
          instanceLabel={name}
          instanceOrigin="https://instance.example"
        />,
      ),
    );
    await act(async () => host.querySelector<HTMLButtonElement>("[data-brand-name]")!.click());
    const copy = document.querySelector<HTMLButtonElement>("[data-brand-copy-origin]")!;
    expect(copy.getAttribute("aria-label")).toBe("copy");
    await act(async () => copy.click());
    expect(writeText).toHaveBeenCalledWith("https://instance.example");
    expect(copy.getAttribute("aria-label")).toBe("copied");
  });

  it("offers no copy key without a public address", async () => {
    await act(async () =>
      root.render(<SidebarBrandName productName="CCCC" instanceLabel={name} />),
    );
    await act(async () => host.querySelector<HTMLButtonElement>("[data-brand-name]")!.click());
    expect(details()).not.toBeNull();
    expect(document.querySelector("[data-brand-copy-origin]")).toBeNull();
  });

  it("toggles on a tap or Enter, where there is no hover", async () => {
    await act(async () =>
      root.render(<SidebarBrandName productName="CCCC" instanceLabel={name} />),
    );
    const trigger = host.querySelector<HTMLButtonElement>("[data-brand-name]")!;
    // A plain button, so Enter and Space activate it like a tap.
    expect(trigger.tagName).toBe("BUTTON");
    expect(trigger.getAttribute("aria-label")).toBe("CCCC · sidebarInstanceInfo");
    await act(async () => trigger.click());
    // With no public address the card says the instance has no remote access.
    expect(details()?.textContent).toContain("connect.noRemoteAccess");
    expect(trigger.getAttribute("aria-expanded")).toBe("true");
    await act(async () => trigger.click());
    expect(details()).toBeNull();
  });
});
