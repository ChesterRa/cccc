// @vitest-environment happy-dom
import { act, type RefObject } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { GroupWorkArea, type ComposerCompactState, type RuntimeActorView } from "./GroupWorkArea";
import type { Actor } from "../../types";
import { terminalPageLayout } from "./groupWorkLayout";
import { useUIStore } from "../../stores/useUIStore";
import {
  setTerminalPaneLimit,
  TERMINAL_PANE_LIMIT_STORAGE_KEY,
} from "../../stores/terminalPaneLimit";
import { GROUP_TERMINAL_TAB } from "../../features/groupTerminal/groupTerminalAccess";
import {
  EMPTY_GROUP_TERMINAL,
  useGroupTerminalStore,
} from "../../features/groupTerminal/groupTerminalStore";

vi.mock("../../features/groupTerminal/GroupTerminalPane", () => ({
  GroupTerminalPane: ({
    isVisible,
    density,
    onMaximize,
    onDismissPane,
  }: {
    isVisible: boolean;
    density: string;
    onMaximize?: () => void;
    onDismissPane?: () => void;
  }) => (
    <div
      data-group-terminal-stub
      data-visible={String(isVisible)}
      data-density={density}
      data-maximize={String(Boolean(onMaximize))}
    >
      {onDismissPane ? (
        <button data-dismiss-pane onClick={onDismissPane}>
          dismiss
        </button>
      ) : null}
    </div>
  ),
}));

vi.mock("react-i18next", async (importOriginal) => ({
  ...(await importOriginal<typeof import("react-i18next")>()),
  useTranslation: () => ({ t: (key: string) => key }),
}));
(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;
let host: HTMLDivElement;
let root: Root;
let controlsHost: HTMLDivElement;
let panelsHost: HTMLDivElement;
let width = 1200;
let height = 860;
// The chat column holds the work area and the composer; it keeps its height when the
// composer grows and changes it when the window does.
let outerHeight = 1000;
let resize: () => void;
const actors = Array.from({ length: 8 }, (_, index) => ({ id: `actor-${index + 1}` }));

function FixtureActor({
  id,
  groupId,
  isVisible,
  density,
  onMaximize,
  onRestoreLayout,
  restoreLayout,
}: RuntimeActorView & { id: string; groupId: string }) {
  return (
    <div data-pane-density={density}>
      <span id={`runtime-inspector-${groupId}-${id}`}>{id}</span>
      {onMaximize ? (
        <button data-maximize={id} onClick={onMaximize}>
          maximize
        </button>
      ) : null}
      {onRestoreLayout ? (
        <button data-restore-layout={id} data-restore-to={restoreLayout} onClick={onRestoreLayout}>
          restore
        </button>
      ) : null}
      <div className="xterm">
        <textarea
          className="xterm-helper-textarea"
          data-terminal={id}
          data-visible={String(isVisible)}
        />
      </div>
    </div>
  );
}

function Fixture({
  groupId = "g1",
  count = 8,
  loading = false,
  covered = false,
  errorActorId = "",
  webActorId = "",
  overrides = {} as Record<string, Partial<Actor>>,
  composerState = undefined as RefObject<ComposerCompactState> | undefined,
  smallScreen = false,
}) {
  return (
    <section data-chat-column>
      <GroupWorkArea
        groupId={groupId}
        actors={actors
          .slice(0, count)
          .map((actor) =>
            actor.id === errorActorId
              ? { ...actor, effective_working_state: "error" }
              : actor.id === webActorId
                ? { ...actor, runtime: "web_model", runner: "headless" }
                : { ...actor, ...overrides[actor.id] },
          )}
        availableGroupIds={["g1", "g2"]}
        isDark={false}
        isVisible
        covered={covered}
        loading={loading}
        workControlsHost={controlsHost}
        sidePanelControlsHost={panelsHost}
        isSmallScreen={smallScreen}
        sidePanelControls={<button>presentation</button>}
        renderActor={(id, view) => <FixtureActor id={id} groupId={groupId} {...view} />}
        composerState={composerState}
      >
        <div data-message>message history</div>
      </GroupWorkArea>
    </section>
  );
}

async function render(
  props: {
    groupId?: string;
    count?: number;
    loading?: boolean;
    covered?: boolean;
    errorActorId?: string;
    webActorId?: string;
    overrides?: Record<string, Partial<Actor>>;
    composerState?: RefObject<ComposerCompactState>;
    smallScreen?: boolean;
  } = {},
) {
  await act(async () => {
    root.render(<Fixture {...props} />);
  });
}
async function click(selector: string) {
  await act(async () => {
    (host.querySelector<HTMLButtonElement>(selector) ||
      controlsHost.querySelector<HTMLButtonElement>(selector))!.click();
  });
}

beforeEach(() => {
  // Four panes, with four as the layout a pane's restore key returns to.
  setTerminalPaneLimit(4);
  setTerminalPaneLimit(1);
  setTerminalPaneLimit(4);
  localStorage.clear();
  useUIStore.setState({
    chatSessions: {},
    activeTab: "chat",
    isWebAdmin: null,
    webReadOnly: false,
    terminalReveal: null,
  });
  useGroupTerminalStore.setState({ byGroup: {} });
  width = 1200;
  height = 860;
  outerHeight = 1000;
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockImplementation(() => width);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(
    function (this: HTMLElement) {
      return this.hasAttribute("data-chat-column") ? outerHeight : height;
    },
  );
  // Menus measure themselves with their own observers; resize() drives the work area's.
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private readonly callback: () => void;
      constructor(cb: () => void) {
        this.callback = cb;
      }
      observe(element: Element) {
        if (element.hasAttribute("data-group-work-area")) resize = this.callback;
      }
      unobserve() {}
      disconnect() {}
    },
  );
  host = document.createElement("div");
  document.body.appendChild(host);
  controlsHost = document.createElement("div");
  document.body.appendChild(controlsHost);
  panelsHost = document.createElement("div");
  document.body.appendChild(panelsHost);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  controlsHost.remove();
  panelsHost.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

describe("Group work area", () => {
  it("waits for work-area measurement before mounting tiled terminals", async () => {
    width = 0;
    height = 0;
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render();
    expect(host.querySelectorAll("[data-terminal]")).toHaveLength(0);
    width = 1200;
    height = 540;
    await act(async () => resize());
    expect(host.querySelectorAll('[data-terminal][data-visible="true"]')).toHaveLength(2);
  });

  it("offers the layout menu only where a limit can change the page, like the panes' size keys", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render();
    const menu = () => controlsHost.querySelector("[data-terminal-layout]");
    expect(menu()).not.toBeNull();
    // Narrower than two readable panes: every limit shows one pane, so there is nothing to pick.
    width = 900;
    await act(async () => resize());
    expect(host.querySelectorAll('[data-terminal][data-visible="true"]')).toHaveLength(1);
    expect(menu()).toBeNull();
    expect(host.querySelector("[data-maximize]")).toBeNull();
    width = 1200;
    await act(async () => resize());
    expect(menu()).not.toBeNull();
  });

  it("keeps an off-page failed owner reachable and clears attention once it is in view", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ errorActorId: "actor-8" });
    const attention = controlsHost.querySelector<HTMLButtonElement>(
      '[aria-label="workView.otherAttention"]',
    )!;
    expect(attention).not.toBeNull();
    await act(async () => attention.click());
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    expect(host.querySelector('[data-terminal="actor-8"][data-visible="true"]')).not.toBeNull();
    expect(controlsHost.querySelector('[aria-label="workView.otherAttention"]')).toBeNull();
    await click('[aria-label="workView.previous"]');
    expect(controlsHost.querySelector('[aria-label="workView.otherAttention"]')).not.toBeNull();
    await render();
    expect(controlsHost.querySelector('[aria-label="workView.otherAttention"]')).toBeNull();
  });
  it("flags an off-page terminal CCCC cannot observe only when its own report asks for the user", async () => {
    const terminal = (state?: "idle" | "blocked"): Partial<Actor> => ({
      running: true,
      effective_working_state: "waiting",
      effective_working_reason: "pty_running_state_unknown",
      ...(state
        ? {
            terminal_program_status: {
              session_started_at: "2026-12-07T00:00:00Z",
              revision: 1,
              state,
              waiting_for: state === "blocked" ? "permission" : null,
            },
          }
        : {}),
    });
    const attention = () =>
      controlsHost.querySelector<HTMLButtonElement>('[aria-label="workView.otherAttention"]');
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ overrides: { "actor-6": terminal(), "actor-7": terminal("idle") } });
    expect(attention()).toBeNull();

    await render({ overrides: { "actor-6": terminal(), "actor-7": terminal("blocked") } });
    await act(async () => attention()!.click());
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    expect(host.querySelector('[data-terminal="actor-7"][data-visible="true"]')).not.toBeNull();

    // A managed session waiting on the user (an ACP permission request) still counts.
    await click('[aria-label="workView.previous"]');
    await render({
      overrides: {
        "actor-6": terminal(),
        "actor-8": {
          running: true,
          runner: "headless",
          effective_working_state: "waiting",
          effective_working_reason: "provider_headless_session",
        },
      },
    });
    expect(attention()).not.toBeNull();
  });
  it("paginates by the panes that fit and keeps each group's view and page through switching", async () => {
    await render();
    expect(host.querySelectorAll("[data-terminal]")).toHaveLength(0);
    await click('[aria-label="workView.label"] button:last-child');
    expect(host.querySelectorAll('[data-terminal][data-visible="true"]')).toHaveLength(4);
    const first = host.querySelector<HTMLTextAreaElement>('[data-terminal="actor-1"]')!;
    first.value = "retained input";
    await click('[aria-label="workView.next"]');
    expect(host.querySelector('[data-terminal="actor-5"]')).not.toBeNull();
    expect(host.querySelector('[data-terminal="actor-1"]')).toBe(first);
    expect(first.closest("[inert]")).not.toBeNull();
    await render({ groupId: "g2" });
    expect(host.querySelectorAll('[data-terminal][data-visible="true"]')).toHaveLength(0);
    await click('[aria-label="workView.label"] button:last-child');
    const second = host.querySelector('[data-runtime-group-id="g2"] [data-terminal="actor-1"]');
    expect(second).not.toBe(first);
    expect(second).not.toBeNull();
    await render({ groupId: "g1" });
    expect(host.querySelector('[data-terminal="actor-5"]')).not.toBeNull();
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    expect(host.querySelector("[data-group-message-view]")?.getAttribute("inert")).not.toBeNull();
    await click('[aria-label="workView.previous"]');
    expect(host.querySelector('[data-runtime-group-id="g1"] [data-terminal="actor-1"]')).toBe(
      first,
    );
    expect(first.value).toBe("retained input");
  });

  it.each([
    [1200, 860, 4],
    [1920, 540, 2],
    [1200, 540, 2],
    [900, 1000, 1],
    [390, 844, 1],
  ])("keeps panes readable in a %i by %i work area", (availableWidth, availableHeight, count) => {
    expect(terminalPageLayout(8, 0, availableWidth, availableHeight).pageSize).toBe(count);
  });

  it.each([
    [4, 1200, 860, 4],
    [2, 1200, 860, 2],
    [1, 1200, 860, 1],
    [4, 1200, 540, 2],
    [2, 1200, 540, 2],
    [2, 900, 1000, 1],
  ])("caps a page at %i panes in a %i by %i work area", (limit, w, h, count) => {
    expect(terminalPageLayout(8, 0, w, h, limit).pageSize).toBe(count);
  });

  it("applies the chosen layout to every Group, keeps the page's first member and remembers it", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    useUIStore.getState().setGroupTerminalPage("g1", 1);
    await render();
    expect(host.querySelector('[data-terminal="actor-5"][data-visible="true"]')).not.toBeNull();
    await click("[data-terminal-layout]");
    await act(async () => {
      document.querySelector<HTMLButtonElement>('[role="menuitemradio"][data-value="2"]')!.click();
    });
    const visible = () =>
      [...host.querySelectorAll('[data-terminal][data-visible="true"]')].map((node) =>
        node.getAttribute("data-terminal"),
      );
    const grid = host.querySelector<HTMLElement>('[data-group-terminal-view="visible"]')!;
    expect(grid.style.gridTemplateRows).toBe("minmax(0,1fr)");
    expect(visible()).toEqual(["actor-5", "actor-6"]);
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(2);
    expect(localStorage.getItem(TERMINAL_PANE_LIMIT_STORAGE_KEY)).toBe("2");
    width = 900;
    await act(async () => resize());
    expect(visible()).toEqual(["actor-5"]);
    width = 1200;
    await act(async () => resize());
    expect(visible()).toEqual(["actor-5", "actor-6"]);
    expect(localStorage.getItem(TERMINAL_PANE_LIMIT_STORAGE_KEY)).toBe("2");
    await render({ groupId: "g2" });
    await click('[aria-label="workView.label"] button:last-child');
    expect(
      host.querySelectorAll('[data-runtime-group-id="g2"] [data-terminal][data-visible="true"]'),
    ).toHaveLength(2);
  });

  it("keeps the terminal last in use when the layout menu takes focus", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render();
    const terminal = host.querySelector<HTMLTextAreaElement>('[data-terminal="actor-3"]')!;
    terminal.value = "retained input";
    terminal.focus();
    await click("[data-terminal-layout]");
    await act(async () => {
      document.querySelector<HTMLButtonElement>('[role="menuitemradio"][data-value="1"]')!.click();
    });
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(2);
    expect(host.querySelector('[data-terminal="actor-3"][data-visible="true"]')).toBe(terminal);
    expect(terminal.value).toBe("retained input");
    // Another Group with the same Actor IDs does not inherit that focus.
    await render({ groupId: "g2" });
    await click('[aria-label="workView.label"] button:last-child');
    await click("[data-terminal-layout]");
    await act(async () => {
      document.querySelector<HTMLButtonElement>('[role="menuitemradio"][data-value="4"]')!.click();
    });
    await click("[data-terminal-layout]");
    await act(async () => {
      document.querySelector<HTMLButtonElement>('[role="menuitemradio"][data-value="2"]')!.click();
    });
    expect(useUIStore.getState().chatSessions.g2.terminalPage).toBe(0);
  });

  it("says when the work area shows fewer panes than chosen, but not for a short Group", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    height = 540;
    await render();
    const trigger = () => controlsHost.querySelector<HTMLButtonElement>("[data-terminal-layout]");
    expect(trigger()!.title).toContain("workView.layoutReduced");
    await click("[data-terminal-layout]");
    expect(document.querySelector('[role="menu"]')!.textContent).toContain(
      "workView.layoutReduced",
    );
    await render({ count: 2 });
    expect(trigger()!.title).not.toContain("workView.layoutReduced");
    await render({ count: 1 });
    expect(trigger()).toBeNull();
  });

  it("uses two rows for three or four panes, with at most two columns", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ count: 3 });
    const grid = host.querySelector<HTMLElement>('[data-group-terminal-view="visible"]')!;
    expect(grid.style.gridTemplateColumns).toBe("repeat(2,minmax(0,1fr))");
    expect(grid.style.gridTemplateRows).toBe("repeat(2,minmax(0,1fr))");
    expect(host.querySelectorAll('[data-terminal][data-visible="true"]')).toHaveLength(3);
    height = 540;
    await act(async () => resize());
    expect(grid.style.gridTemplateRows).toBe("minmax(0,1fr)");
    expect(host.querySelectorAll('[data-terminal][data-visible="true"]')).toHaveLength(2);
  });

  it("retains the focused terminal and its input when height reduces the page capacity", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    useUIStore.getState().setGroupTerminalPage("g1", 1);
    await render();
    const terminal = host.querySelector<HTMLTextAreaElement>('[data-terminal="actor-7"]')!;
    terminal.value = "retained input";
    terminal.focus();
    height = 540;
    await act(async () => resize());
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(3);
    expect(host.querySelector('[data-terminal="actor-7"][data-visible="true"]')).toBe(terminal);
    expect(document.activeElement).toBe(terminal);
    expect(terminal.value).toBe("retained input");
    height = 860;
    await act(async () => resize());
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    expect(host.querySelector('[data-terminal="actor-7"][data-visible="true"]')).toBe(terminal);
    expect(terminal.value).toBe("retained input");
  });

  it("keeps Actor order when a non-retained Web Model returns to the grid", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ count: 4, webActorId: "actor-3" });
    height = 540;
    await act(async () => resize());
    expect(host.querySelector('[data-terminal="actor-3"]')).toBeNull();
    height = 860;
    await act(async () => resize());
    expect(
      [...host.querySelectorAll('[data-terminal][data-visible="true"]')].map((node) =>
        node.getAttribute("data-terminal"),
      ),
    ).toEqual(["actor-1", "actor-2", "actor-3", "actor-4"]);
  });

  it("makes a pane's 「一屏 1 个」 the menu's layout on that member, and its restore key the way back", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render();
    const terminal = host.querySelector<HTMLTextAreaElement>('[data-terminal="actor-2"]')!;
    terminal.value = "unfinished input";
    await click('[data-maximize="actor-2"]');
    // The real terminal view with one pane per page: the menu says 1, the pager pages members.
    expect(localStorage.getItem(TERMINAL_PANE_LIMIT_STORAGE_KEY)).toBe("1");
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    expect(host.querySelector('[data-terminal="actor-2"][data-visible="true"]')).toBe(terminal);
    expect(terminal.value).toBe("unfinished input");
    expect(host.querySelector('[role="dialog"]')).toBeNull();
    expect(controlsHost.querySelector("[data-terminal-layout]")).not.toBeNull();
    expect(controlsHost.querySelector('[aria-label="workView.pages"]')).not.toBeNull();
    terminal.focus();
    for (const key of ["Escape", "Tab"]) {
      const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true });
      terminal.dispatchEvent(event);
      expect(event.defaultPrevented).toBe(false);
    }
    // Paging on, then back to four panes on the page that holds the member now shown.
    await click('[aria-label="workView.next"]');
    const restore = host.querySelector<HTMLButtonElement>('[data-restore-layout="actor-3"]')!;
    expect(restore.dataset.restoreTo).toBe("4");
    await act(async () => restore.click());
    expect(localStorage.getItem(TERMINAL_PANE_LIMIT_STORAGE_KEY)).toBe("4");
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(0);
    expect(host.querySelector('[data-terminal="actor-2"]')).toBe(terminal);
    expect(host.querySelectorAll('[data-terminal][data-visible="true"]')).toHaveLength(4);
  });

  it("gives a pane's 「一屏 1 个」 the same result as choosing it in the menu on that member", async () => {
    const outcome = () => ({
      limit: localStorage.getItem(TERMINAL_PANE_LIMIT_STORAGE_KEY),
      page: useUIStore.getState().chatSessions.g1.terminalPage,
      shown: [...host.querySelectorAll('[data-terminal][data-visible="true"]')].map((node) =>
        node.getAttribute("data-terminal"),
      ),
    });
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    useUIStore.getState().setGroupTerminalPage("g1", 1);
    await render();
    host.querySelector<HTMLTextAreaElement>('[data-terminal="actor-7"]')!.focus();
    await click("[data-terminal-layout]");
    await act(async () => {
      document.querySelector<HTMLButtonElement>('[role="menuitemradio"][data-value="1"]')!.click();
    });
    const fromMenu = outcome();
    expect(fromMenu).toEqual({ limit: "1", page: 6, shown: ["actor-7"] });

    await act(async () => setTerminalPaneLimit(2));
    useUIStore.getState().setGroupTerminalPage("g1", 3);
    await render();
    await click('[data-maximize="actor-7"]');
    expect(outcome()).toEqual(fromMenu);
    // The layout it replaced, two panes, is where its restore key goes.
    expect(
      host.querySelector<HTMLElement>('[data-restore-layout="actor-7"]')?.dataset.restoreTo,
    ).toBe("2");
  });

  it("suspends hidden tiles and retains the current page DOM across view changes", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ count: 2 });
    await act(async () => new Promise((resolve) => setTimeout(resolve, 10)));
    const terminal = host.querySelector('[data-terminal="actor-1"]');
    await click('[aria-label="workView.label"] button:first-child');
    expect(host.querySelector('[data-terminal="actor-1"]')).toBe(terminal);
    expect(host.querySelectorAll('[data-visible="true"]')).toHaveLength(0);
    await click('[aria-label="workView.label"] button:last-child');
    expect(host.querySelector('[data-terminal="actor-1"]')).toBe(terminal);
  });

  it("clamps stale pages without erasing preferences during hydration and adapts to narrow space", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    useUIStore.getState().setGroupTerminalPage("g1", 1);
    await render({ count: 0, loading: true });
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    await render();
    expect(host.querySelector('[data-terminal="actor-5"]')).not.toBeNull();
    width = 390;
    await act(async () => resize());
    expect(host.querySelectorAll('[data-terminal][data-visible="true"]')).toHaveLength(1);
    expect(terminalPageLayout(2, 9, 1200, 860)).toMatchObject({ page: 0, pageCount: 1 });
    expect(panelsHost.textContent).toContain("presentation");
    expect(controlsHost.textContent).not.toContain("presentation");
    expect(host.querySelector('[data-terminal="actor-5"]')).not.toBeNull();
    // Page 1 of four panes began at actor-5; one pane keeps that terminal in view.
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(4);
  });
});

describe("Group terminal in the work area", () => {
  const runTerminal = () =>
    useGroupTerminalStore.setState({
      byGroup: {
        g1: { ...EMPTY_GROUP_TERMINAL, loaded: true, running: true, generation: "gen-1" },
      },
    });
  const terminal = () =>
    host.querySelector<HTMLElement>(`[data-runtime-actor-id="${GROUP_TERMINAL_TAB}"]`);
  const stub = () => host.querySelector<HTMLElement>("[data-group-terminal-stub]");

  it("joins the grid after the members while it runs and pages with them", async () => {
    useUIStore.setState({ isWebAdmin: true });
    runTerminal();
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ count: 3 });
    const panes = [...host.querySelectorAll<HTMLElement>("[data-runtime-actor-id]")].filter(
      (pane) => !pane.classList.contains("hidden"),
    );
    expect(panes.map((pane) => pane.dataset.runtimeActorId)).toEqual([
      "actor-1",
      "actor-2",
      "actor-3",
      GROUP_TERMINAL_TAB,
    ]);
    expect(stub()?.dataset).toMatchObject({
      visible: "true",
      density: "compact",
      maximize: "true",
    });

    await render({ count: 4 });
    expect(terminal()?.classList.contains("hidden")).toBe(true);
    expect(stub()?.dataset.visible).toBe("false");
    await click('[aria-label="workView.next"]');
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    expect(stub()?.dataset.visible).toBe("true");
  });

  it("joins the grid when its key asks while closed, can be put away, and leaves once it stops", async () => {
    useUIStore.setState({ isWebAdmin: true });
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ count: 3 });
    expect(terminal()).toBeNull();
    // The dock key and a reply's command reveal it: its panel, where starting stays a click.
    await act(async () => useUIStore.getState().revealTerminal("g1", GROUP_TERMINAL_TAB));
    expect(stub()?.dataset.visible).toBe("true");
    expect(terminal()?.querySelector("[data-terminal-reveal]")).not.toBeNull();
    await click("[data-dismiss-pane]");
    expect(terminal()).toBeNull();

    await act(async () => useUIStore.getState().revealTerminal("g1", GROUP_TERMINAL_TAB));
    runTerminal();
    await render({ count: 3 });
    // Running, it is a pane like the members: no put-away key.
    expect(host.querySelector("[data-dismiss-pane]")).toBeNull();
    await act(async () =>
      useGroupTerminalStore.setState({
        byGroup: { g1: { ...EMPTY_GROUP_TERMINAL, loaded: true, running: false } },
      }),
    );
    expect(terminal()).toBeNull();
  });

  it("is absent for anyone but this instance's administrator", async () => {
    runTerminal();
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ count: 3 });
    expect(terminal()).toBeNull();
    useUIStore.setState({ isWebAdmin: true, webReadOnly: true });
    await render({ count: 3 });
    expect(terminal()).toBeNull();
  });
});

it("makes the covered work area inert while keeping portalled header controls usable", async () => {
  await render({ covered: true });
  const area = host.querySelector("[data-group-work-area]")!;
  expect(area.hasAttribute("inert")).toBe(true);
  expect(area.getAttribute("aria-hidden")).toBe("true");
  expect(controlsHost.querySelector("button")!.closest("[inert]")).toBeNull();
  expect(panelsHost.querySelector("button")!.closest("[inert]")).toBeNull();
  await render({ covered: false });
  expect(area.hasAttribute("inert")).toBe(false);
});

describe("Terminal view with the message composer and member bar", () => {
  const visiblePanes = () =>
    [...host.querySelectorAll<HTMLElement>("[data-runtime-actor-id]")]
      .filter((pane) => !pane.classList.contains("hidden"))
      .map((pane) => pane.dataset.runtimeActorId);
  const composerRef = () =>
    ({ current: { groupId: "g1", compact: true } }) as { current: ComposerCompactState };
  const nextFrame = () =>
    act(async () => {
      await new Promise((resolve) => requestAnimationFrame(() => resolve(undefined)));
    });

  it("keeps the same panes and page while the composer is expanded, and restores after", async () => {
    const state = composerRef();
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ composerState: state });
    expect(visiblePanes()).toEqual(["actor-1", "actor-2", "actor-3", "actor-4"]);

    // The composer expands: the work area loses height while the chat column keeps it.
    state.current = { groupId: "g1", compact: false };
    height = 680;
    await act(async () => resize());
    expect(visiblePanes()).toEqual(["actor-1", "actor-2", "actor-3", "actor-4"]);

    // Turning the page while typing is the user's choice; it stays after the composer closes.
    await click('[aria-label="workView.next"]');
    expect(visiblePanes()).toEqual(["actor-5", "actor-6", "actor-7", "actor-8"]);
    state.current = { groupId: "g1", compact: true };
    height = 860;
    await act(async () => resize());
    expect(visiblePanes()).toEqual(["actor-5", "actor-6", "actor-7", "actor-8"]);
  });

  it("re-pages for a real resize even while the composer is expanded", async () => {
    const state = composerRef();
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ composerState: state });
    // The composer expands first: the anchor holds four panes.
    state.current = { groupId: "g1", compact: false };
    height = 680;
    await act(async () => resize());
    expect(visiblePanes()).toHaveLength(4);
    // Then the window itself gets shorter at the same width: the anchor goes, the page re-forms.
    height = 600;
    outerHeight = 820;
    await act(async () => resize());
    expect(visiblePanes()).toHaveLength(2);

    // A width change while typing re-forms it too.
    state.current = { groupId: "g1", compact: true };
    height = 860;
    outerHeight = 1000;
    await act(async () => resize());
    state.current = { groupId: "g1", compact: false };
    height = 680;
    await act(async () => resize());
    expect(visiblePanes()).toHaveLength(4);
    width = 1000;
    await act(async () => resize());
    expect(visiblePanes()).toHaveLength(1);
  });

  it("takes no anchor from another Group or from a composer already open on arrival", async () => {
    const state = composerRef();
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    useUIStore.getState().setGroupWorkView("g2", "terminals");
    await render({ composerState: state });
    expect(visiblePanes()).toHaveLength(4);
    // Another Group whose composer holds a draft: the first measurement uses the real space.
    state.current = { groupId: "g2", compact: false };
    height = 680;
    await render({ groupId: "g2", composerState: state });
    await act(async () => resize());
    expect(visiblePanes()).toHaveLength(2);
  });

  it("shows full content only in a pane whose real box is large enough", async () => {
    setTerminalPaneLimit(1);
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ count: 3 });
    const density = () =>
      host.querySelector<HTMLElement>('[data-runtime-actor-id="actor-1"] [data-pane-density]')
        ?.dataset;
    expect(density()).toMatchObject({ paneDensity: "full" });
    height = 560;
    await act(async () => resize());
    expect(density()?.paneDensity).toBe("compact");

    setTerminalPaneLimit(4);
    height = 860;
    await render({ count: 3 });
    await act(async () => resize());
    expect(density()?.paneDensity).toBe("compact");
  });

  it("shows a member from either bar within the current layout, framing its pane", async () => {
    const reveal = (actorId: string) =>
      act(async () => useUIStore.getState().revealTerminal("g1", actorId));
    const framed = () =>
      [...host.querySelectorAll("[data-terminal-reveal]")].map(
        (frame) => frame.closest<HTMLElement>("[data-runtime-actor-id]")?.dataset.runtimeActorId,
      );
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render();
    expect(visiblePanes()).toEqual(["actor-1", "actor-2", "actor-3", "actor-4"]);

    // On this page: the page stays, the pane is framed and its terminal takes focus.
    await reveal("actor-3");
    await nextFrame();
    expect(useUIStore.getState().chatSessions.g1?.terminalPage ?? 0).toBe(0);
    expect(framed()).toEqual(["actor-3"]);
    expect(document.activeElement).toBe(host.querySelector('[data-terminal="actor-3"]'));
    expect(useUIStore.getState().terminalReveal).toBeNull();

    // On another page: the page turns; the layout stays four panes.
    await reveal("actor-6");
    await nextFrame();
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    expect(visiblePanes()).toEqual(["actor-5", "actor-6", "actor-7", "actor-8"]);
    expect(framed()).toEqual(["actor-6"]);
    expect(document.activeElement).toBe(host.querySelector('[data-terminal="actor-6"]'));

    // The same member again starts its frame again.
    const frame = host.querySelector("[data-terminal-reveal]");
    await reveal("actor-6");
    expect(host.querySelector("[data-terminal-reveal]")).not.toBe(frame);
    await act(async () => new Promise((resolve) => setTimeout(resolve, 1300)));
    expect(framed()).toEqual([]);
  });

  it("gives the focus to the latest of two reveals that arrive before a frame", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render();
    // Two members on this page, both placed before a frame: the first one's frame must not
    // take the focus that the second one's guard would then keep.
    act(() => useUIStore.getState().revealTerminal("g1", "actor-2"));
    act(() => useUIStore.getState().revealTerminal("g1", "actor-3"));
    await nextFrame();
    expect(document.activeElement).toBe(host.querySelector('[data-terminal="actor-3"]'));
  });

  it("ends a member key from the messages in the state one from the terminal view gives", async () => {
    const state = () => {
      const { chatSessions, terminalReveal } = useUIStore.getState();
      return {
        view: chatSessions.g1.workView,
        page: chatSessions.g1.terminalPage,
        reveal: terminalReveal,
        menu: Boolean(controlsHost.querySelector("[data-terminal-layout]")),
        pager: Boolean(controlsHost.querySelector('[aria-label="workView.pages"]')),
        shown: visiblePanes(),
        framed: host
          .querySelector("[data-terminal-reveal]")
          ?.closest<HTMLElement>("[data-runtime-actor-id]")?.dataset.runtimeActorId,
      };
    };
    await render();
    expect(host.querySelector("[data-group-message-view]")?.classList.contains("hidden")).toBe(
      false,
    );
    await act(async () => useUIStore.getState().revealTerminal("g1", "actor-6"));
    const fromMessages = state();
    expect(fromMessages).toEqual({
      view: "terminals",
      page: 1,
      reveal: null,
      menu: true,
      pager: true,
      shown: ["actor-5", "actor-6", "actor-7", "actor-8"],
      framed: "actor-6",
    });
    expect(host.querySelector("[data-group-message-view]")?.classList.contains("hidden")).toBe(
      true,
    );

    useUIStore.getState().setGroupTerminalPage("g1", 0);
    await render();
    await act(async () => useUIStore.getState().revealTerminal("g1", "actor-6"));
    expect(state()).toEqual(fromMessages);
    // Messages is the way back, and the lit Terminals key does nothing.
    const [messages, terminals] = controlsHost.querySelectorAll<HTMLButtonElement>(
      '[aria-label="workView.label"] button',
    );
    await act(async () => terminals.click());
    expect(useUIStore.getState().chatSessions.g1.workView).toBe("terminals");
    await act(async () => messages.click());
    expect(useUIStore.getState().chatSessions.g1.workView).toBe("messages");
  });

  it("places a reveal from the messages by the space the terminal view really has", async () => {
    await render();
    // Switching from the messages adds the terminal view's member bar: four panes no longer
    // fit. The reveal waits for the observer instead of paging by the old size.
    height = 690;
    await act(async () => useUIStore.getState().revealTerminal("g1", "actor-3"));
    expect(useUIStore.getState().terminalReveal?.actorId).toBe("actor-3");
    await act(async () => resize());
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);
    expect(visiblePanes()).toEqual(["actor-3", "actor-4"]);
    expect(
      host.querySelector('[data-runtime-actor-id="actor-3"] [data-terminal-reveal]'),
    ).not.toBeNull();
  });

  it("leaves focus with someone typing or in an open window when a reveal arrives late", async () => {
    const draft = document.createElement("textarea");
    const dialog = document.createElement("div");
    dialog.setAttribute("role", "dialog");
    const close = document.createElement("button");
    dialog.appendChild(close);
    document.body.append(draft, dialog);
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render();
    for (const [keeper, actorId, page] of [
      [draft, "actor-6", 1],
      [close, "actor-2", 0],
    ] as const) {
      keeper.focus();
      await act(async () => useUIStore.getState().revealTerminal("g1", actorId));
      await nextFrame();
      expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(page);
      expect(
        host.querySelector(`[data-runtime-actor-id="${actorId}"] [data-terminal-reveal]`),
      ).not.toBeNull();
      expect(document.activeElement).toBe(keeper);
    }
    draft.remove();
    dialog.remove();
  });

  it("waits for members still loading and drops a reveal of one that is gone", async () => {
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ count: 4, loading: true });
    await act(async () => useUIStore.getState().revealTerminal("g1", "actor-6"));
    expect(useUIStore.getState().terminalReveal?.actorId).toBe("actor-6");
    await render({ count: 8 });
    expect(useUIStore.getState().terminalReveal).toBeNull();
    expect(useUIStore.getState().chatSessions.g1.terminalPage).toBe(1);

    // A member that is gone: the request ends, the view stays the terminals, the page stays.
    await act(async () => useUIStore.getState().revealTerminal("g1", "actor-99"));
    expect(useUIStore.getState().terminalReveal).toBeNull();
    expect(useUIStore.getState().chatSessions.g1).toMatchObject({
      workView: "terminals",
      terminalPage: 1,
    });
  });

  it("on a phone focuses the pane itself, and offers no layout keys where one pane fits", async () => {
    width = 390;
    height = 700;
    useUIStore.getState().setGroupWorkView("g1", "terminals");
    await render({ smallScreen: true });
    expect(host.querySelector("[data-maximize]")).toBeNull();
    expect(host.querySelector("[data-restore-layout]")).toBeNull();
    await act(async () => useUIStore.getState().revealTerminal("g1", "actor-2"));
    await nextFrame();
    expect(document.activeElement).toBe(
      host.querySelector('[data-runtime-group-id="g1"][data-runtime-actor-id="actor-2"]'),
    );
    // A wide area with one member on its page: nothing to show alone either.
    width = 1200;
    height = 860;
    await render({ count: 5 });
    await act(async () => resize());
    await click('[aria-label="workView.next"]');
    expect(visiblePanes()).toEqual(["actor-5"]);
    expect(host.querySelector('[data-maximize="actor-5"]')).toBeNull();
  });
});
