// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { QuestionBackground } from "./QuestionBackground";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it("offers folding only for long content and keeps the way back when collapsed", async () => {
  let resize!: () => void;
  let content!: HTMLElement;
  let heading!: HTMLElement;
  const disconnect = vi.fn();
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        resize = callback;
      }
      observe(node: HTMLElement) {
        if (node.closest("details")) content = node;
        else heading = node;
      }
      disconnect = disconnect;
    },
  );
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const render = (pending = true) =>
    root.render(
      <QuestionBackground prompt="Which route?" pending={pending}>
        Background text
      </QuestionBackground>,
    );
  try {
    await act(render);
    const details = host.querySelector("details")!;
    const summary = host.querySelector("summary")!;
    content.style.lineHeight = "20px";
    heading.style.lineHeight = "20px";
    let titleHeight = 80;
    Object.defineProperty(heading, "offsetHeight", { get: () => titleHeight });
    let height = 120;
    Object.defineProperty(content, "offsetHeight", { get: () => height });
    await act(resize);
    expect(details.open).toBe(true);
    expect(summary.hidden).toBe(true);
    expect(heading.hasAttribute("data-follow-question")).toBe(false);

    height = 140;
    await act(resize);
    expect(summary.hidden).toBe(false);
    expect(details.open).toBe(true);
    expect(heading.hasAttribute("data-follow-question")).toBe(true);
    titleHeight = 100;
    await act(resize);
    expect(heading.hasAttribute("data-follow-question")).toBe(false);
    titleHeight = 60;
    await act(resize);
    expect(heading.hasAttribute("data-follow-question")).toBe(true);

    details.open = false;
    height = 0;
    await act(resize);
    await act(() => render(false));
    expect(details.open).toBe(false);
    expect(summary.hidden).toBe(false);
    expect(heading.hasAttribute("data-follow-question")).toBe(false);

    details.open = true;
    height = 60;
    await act(resize);
    expect(summary.hidden).toBe(true);
    expect(content.textContent).toBe("Background text");
  } finally {
    await act(() => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  }
  expect(disconnect).toHaveBeenCalled();
});
