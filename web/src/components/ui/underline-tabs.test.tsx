// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { UnderlineTabs } from "./underline-tabs";

describe("UnderlineTabs", () => {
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

  it("uses tab semantics, stable ids and automatic arrow-key activation", async () => {
    const onChange = vi.fn();
    await act(async () =>
      root.render(
        <UnderlineTabs
          ariaLabel="Task view"
          idBase="context-tasks-view"
          tabs={[
            { id: "board", label: "Tasks", panelId: "context-tasks-board-panel" },
            { id: "backlog", label: "Backlog", panelId: "context-tasks-backlog-panel" },
          ]}
          activeId="board"
          onChange={onChange}
        />,
      ),
    );
    const tabs = [...host.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
    expect(host.querySelector('[role="tablist"]')?.getAttribute("aria-label")).toBe("Task view");
    expect(tabs.map((tab) => tab.getAttribute("aria-selected"))).toEqual(["true", "false"]);
    expect(tabs.map((tab) => tab.tabIndex)).toEqual([0, -1]);
    expect(tabs[0].id).toBe("context-tasks-view-tab-board");
    expect(tabs[0].getAttribute("aria-controls")).toBe("context-tasks-board-panel");

    tabs[0].focus();
    await act(async () => {
      tabs[0].dispatchEvent(
        new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true, cancelable: true }),
      );
      await new Promise((resolve) => requestAnimationFrame(resolve));
    });
    expect(onChange).toHaveBeenCalledWith("backlog");
    expect(document.activeElement).toBe(tabs[1]);
  });

  it("manual activation moves focus without changing the selection", async () => {
    const onChange = vi.fn();
    await act(async () =>
      root.render(
        <UnderlineTabs
          ariaLabel="Sections"
          activation="manual"
          tabs={[
            { id: "one", label: "One" },
            { id: "two", label: "Two" },
          ]}
          activeId="one"
          onChange={onChange}
        />,
      ),
    );
    const tabs = [...host.querySelectorAll<HTMLButtonElement>('[role="tab"]')];
    tabs[0].focus();
    await act(async () => {
      tabs[0].dispatchEvent(
        new KeyboardEvent("keydown", { key: "ArrowRight", bubbles: true, cancelable: true }),
      );
      await new Promise((resolve) => requestAnimationFrame(resolve));
    });
    expect(onChange).not.toHaveBeenCalled();
    expect(document.activeElement).toBe(tabs[1]);
  });
  it("keeps hook order stable when every tab becomes disabled", async () => {
    const enabled = [
      { id: "one", label: "One" },
      { id: "two", label: "Two" },
    ];
    const disabled = enabled.map((tab) => ({ ...tab, disabledReason: "Unavailable" }));
    await act(async () =>
      root.render(
        <UnderlineTabs ariaLabel="Sections" tabs={enabled} activeId="one" onChange={vi.fn()} />,
      ),
    );
    expect(host.querySelector('[role="tablist"]')).not.toBeNull();
    await act(async () =>
      root.render(
        <UnderlineTabs ariaLabel="Sections" tabs={disabled} activeId="one" onChange={vi.fn()} />,
      ),
    );
    expect(host.querySelector('[role="tablist"]')).toBeNull();
  });
});
