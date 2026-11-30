// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { useScrimEntry } from "./useScrimEntry";

let host: HTMLDivElement;
let root: Root;
let clock = 0;

function Scrim({
  name,
  open = true,
  hidden = false,
}: {
  name: string;
  open?: boolean;
  hidden?: boolean;
}) {
  const ref = useScrimEntry<HTMLDivElement>(open);
  return hidden ? null : <div ref={ref} data-name={name} />;
}

const entering = (name: string) =>
  host.querySelector(`[data-name="${name}"]`)?.hasAttribute("data-scrim-enter");

const render = (node: React.ReactNode) => act(async () => root.render(node));

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  // Each test starts long after the previous one hid its last scrim.
  clock += 10_000;
  vi.spyOn(performance, "now").mockImplementation(() => clock);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

describe("useScrimEntry", () => {
  it("fades the first scrim in", async () => {
    await render(<Scrim name="menu" />);
    expect(entering("menu")).toBe(true);
  });

  it("keeps the room dark when one layer replaces another in the same commit", async () => {
    await render(<Scrim name="menu" />);
    await render(<Scrim key="settings" name="settings" />);
    expect(entering("menu")).toBeUndefined();
    expect(entering("settings")).toBe(false);
  });

  it("does not fade a scrim that stacks on an open one", async () => {
    await render(<Scrim name="settings" />);
    await render(
      <>
        <Scrim name="settings" />
        <Scrim name="token" />
      </>,
    );
    expect(entering("settings")).toBe(true);
    expect(entering("token")).toBe(false);
  });

  it("fades in again after the page was uncovered for a moment", async () => {
    await render(<Scrim name="menu" />);
    await render(null);
    clock += 51;
    await render(<Scrim name="settings" />);
    expect(entering("settings")).toBe(true);
  });

  it("decides again each time a kept-mounted layer opens, and stops counting when it closes", async () => {
    await render(<Scrim name="chet" open />);
    expect(entering("chet")).toBe(true);
    await render(<Scrim name="chet" open={false} />);
    expect(entering("chet")).toBe(false);
    clock += 100;
    await render(
      <>
        <Scrim name="chet" open={false} />
        <Scrim name="settings" />
      </>,
    );
    expect(entering("settings")).toBe(true);
    await render(<Scrim name="chet" open />);
    expect(entering("chet")).toBe(false);
  });

  it("does not count a layer whose scrim is closed or not rendered", async () => {
    await render(
      <>
        <Scrim name="tiled" hidden />
        <Scrim name="chet" open={false} />
      </>,
    );
    await render(
      <>
        <Scrim name="tiled" hidden />
        <Scrim name="chet" open={false} />
        <Scrim name="menu" />
      </>,
    );
    expect(entering("menu")).toBe(true);
  });

  it("marks only while the fade runs, so turning motion back on does not fade an open scrim", async () => {
    await render(<Scrim name="menu" />);
    expect(entering("menu")).toBe(true);
    act(() => {
      host.querySelector('[data-name="menu"]')!.dispatchEvent(new Event("animationend"));
    });
    expect(entering("menu")).toBe(false);
  });

  it("does not mark a scrim that opens while motion is off", async () => {
    document.documentElement.dataset.lcdMotion = "off";
    try {
      await render(<Scrim name="menu" />);
      expect(entering("menu")).toBe(false);
    } finally {
      delete document.documentElement.dataset.lcdMotion;
    }
  });
});
