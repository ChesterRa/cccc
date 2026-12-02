// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, afterEach, describe, expect, it, vi } from "vite-plus/test";
import { GraphicViewer } from "./GraphicViewer";
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

describe("static graphic navigation", () => {
  let host: HTMLDivElement, root: ReturnType<typeof createRoot>;
  let resize: (width: number, height: number) => void;
  const svg = '<svg viewBox="0 0 12000 8000"></svg>';
  const region = () => host.querySelector<HTMLDivElement>('[role="region"]')!;
  const button = (name: string) =>
    host.querySelector<HTMLButtonElement>(`button[aria-label="graphicViewer.${name}"]`)!;
  const width = () =>
    Number.parseFloat(region().querySelector<HTMLElement>(".select-none")!.style.width);
  beforeEach(() => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(500);
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(400);
    vi.stubGlobal(
      "ResizeObserver",
      class {
        constructor(callback: ResizeObserverCallback) {
          resize = (width, height) =>
            callback(
              [{ contentRect: { width, height } } as ResizeObserverEntry],
              this as unknown as ResizeObserver,
            );
        }
        observe() {
          resize(500, 400);
        }
        disconnect() {}
      },
    );
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });
  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });
  it("fits a large graphic, zooms around the viewport, and resets for a new resource", async () => {
    await act(async () =>
      root.render(<GraphicViewer svg={svg} width={12000} height={8000} alt="Map" />),
    );
    expect(width()).toBeCloseTo(468);
    await act(async () => button("actual").click());
    expect(width()).toBe(12000);
    expect(region().scrollLeft).toBeGreaterThan(5000);
    await act(async () => button("out").click());
    expect(width()).toBe(9600);
    await act(async () => button("fit").click());
    expect(width()).toBeCloseTo(468);
    await act(async () => button("actual").click());
    await act(async () =>
      root.render(
        <GraphicViewer
          svg={svg.replace("8000", "9000")}
          width={12000}
          height={9000}
          alt="Next map"
        />,
      ),
    );
    expect(width()).toBeCloseTo(468);
    expect(region().scrollLeft).toBe(0);
  });
  it("leaves wheel scrolling native and uses explicit controls to zoom", async () => {
    await act(async () =>
      root.render(<GraphicViewer svg={svg} width={12000} height={8000} alt="Map" />),
    );
    const wheel = new WheelEvent("wheel", {
      deltaY: -80,
      clientX: 250,
      clientY: 200,
      bubbles: true,
      cancelable: true,
    });
    await act(async () => region().dispatchEvent(wheel));
    expect(wheel.defaultPrevented).toBe(false);
    expect(width()).toBeCloseTo(468);
    await act(async () => button("in").click());
    expect(width()).toBeGreaterThan(468);
    await act(async () =>
      region().dispatchEvent(
        new KeyboardEvent("keydown", { key: "0", bubbles: true, cancelable: true }),
      ),
    );
    expect(width()).toBeCloseTo(468);
    const outside = new WheelEvent("wheel", { deltaY: 100, bubbles: true, cancelable: true });
    host.dispatchEvent(outside);
    expect(outside.defaultPrevented).toBe(false);
  });
  it.each(["ctrlKey", "metaKey"] as const)(
    "zooms at the pointer for %s+wheel without intercepting ordinary scrolling",
    async (modifier) => {
      await act(async () =>
        root.render(<GraphicViewer svg={svg} width={12000} height={8000} alt="Map" />),
      );
      const modified = new WheelEvent("wheel", {
        ctrlKey: true,
        deltaY: -100,
        clientX: 300,
        clientY: 180,
        bubbles: true,
        cancelable: true,
      });
      // happy-dom's WheelEvent constructor does not populate modifier keys.
      Object.defineProperty(modified, modifier, { value: true });
      await act(async () => region().dispatchEvent(modified));
      expect(modified.defaultPrevented).toBe(true);
      expect(width()).toBeGreaterThan(468);
      const plain = new WheelEvent("wheel", { deltaY: 100, bubbles: true, cancelable: true });
      await act(async () => region().dispatchEvent(plain));
      expect(plain.defaultPrevented).toBe(false);
    },
  );
  it("accumulates modified wheel input delivered before a render", async () => {
    await act(async () =>
      root.render(<GraphicViewer svg={svg} width={12000} height={8000} alt="Map" />),
    );
    await act(async () => {
      for (let index = 0; index < 4; index += 1) {
        const wheel = new WheelEvent("wheel", {
          deltaY: -100,
          clientX: 250,
          clientY: 200,
          bubbles: true,
          cancelable: true,
        });
        Object.defineProperty(wheel, "ctrlKey", { value: true });
        region().dispatchEvent(wheel);
      }
    });
    expect(width()).toBeCloseTo(468 * Math.exp(0.8));
  });
  it("keeps fit responsive when rapid opposing wheel input cancels out", async () => {
    await act(async () =>
      root.render(<GraphicViewer svg={svg} width={12000} height={8000} alt="Map" />),
    );
    await act(async () => {
      for (const deltaY of [-100, 100]) {
        const wheel = new WheelEvent("wheel", {
          deltaY,
          clientX: 250,
          clientY: 200,
          bubbles: true,
          cancelable: true,
        });
        Object.defineProperty(wheel, "ctrlKey", { value: true });
        region().dispatchEvent(wheel);
      }
    });
    expect(width()).toBeCloseTo(468);
    await act(async () => resize(400, 400));
    expect(width()).toBeCloseTo(368);
  });
  it("toggles on a click, distinguishes a drag, and closes only an unmoved blank click", async () => {
    const close = vi.fn();
    await act(async () =>
      root.render(
        <GraphicViewer svg={svg} width={12000} height={8000} alt="Map" onBlankClick={close} />,
      ),
    );
    region().setPointerCapture = vi.fn();
    const image = region().querySelector<HTMLElement>("[data-graphic-image]")!;
    const pointer = (target: Element, type: string, x: number, y: number) =>
      target.dispatchEvent(
        new PointerEvent(type, {
          pointerId: 1,
          pointerType: "mouse",
          button: 0,
          clientX: x,
          clientY: y,
          bubbles: true,
          cancelable: true,
        }),
      );
    await act(async () => {
      pointer(image, "pointerdown", 100, 100);
      pointer(region(), "pointerup", 100, 100);
    });
    expect(width()).toBe(12000);
    await act(async () => {
      pointer(image, "pointerdown", 100, 100);
      pointer(region(), "pointermove", 130, 100);
      pointer(region(), "pointerup", 130, 100);
      pointer(region(), "pointerdown", 40, 40);
      pointer(region(), "pointermove", 70, 40);
      pointer(region(), "pointerup", 70, 40);
    });
    expect(width()).toBe(12000);
    expect(close).not.toHaveBeenCalled();
    await act(async () => {
      pointer(region(), "pointerdown", 40, 40);
      pointer(region(), "pointerup", 40, 40);
    });
    // Keep the modal mounted through the browser's subsequent click; removing it at
    // pointerup can send a touch-generated click to a control below the modal.
    expect(close).not.toHaveBeenCalled();
    const click = new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 });
    await act(async () => region().dispatchEvent(click));
    expect(close).toHaveBeenCalledOnce();
    expect(click.defaultPrevented).toBe(true);
  });
  it("requires two touch taps to toggle and leaves SVG links alone", async () => {
    const linked = '<svg viewBox="0 0 12000 8000"><a href="#detail"><text>Detail</text></a></svg>';
    await act(async () =>
      root.render(<GraphicViewer svg={linked} width={12000} height={8000} alt="Map" />),
    );
    region().setPointerCapture = vi.fn();
    const image = region().querySelector<HTMLElement>("[data-graphic-image]")!;
    const pointer = (target: Element, type: string) =>
      target.dispatchEvent(
        new PointerEvent(type, {
          pointerId: 2,
          pointerType: "touch",
          button: 0,
          clientX: 100,
          clientY: 100,
          bubbles: true,
          cancelable: true,
        }),
      );
    await act(async () => {
      pointer(image, "pointerdown");
      pointer(region(), "pointerup");
    });
    expect(width()).toBeCloseTo(468);
    await act(async () => {
      pointer(image, "pointerdown");
      pointer(region(), "pointerup");
    });
    expect(width()).toBe(12000);
    const linkDown = new PointerEvent("pointerdown", {
      pointerId: 3,
      pointerType: "mouse",
      button: 0,
      bubbles: true,
      cancelable: true,
    });
    await act(async () => region().querySelector("a")!.dispatchEvent(linkDown));
    expect(linkDown.defaultPrevented).toBe(false);
    expect(width()).toBe(12000);
  });
  it("steps on a fitted image's horizontal mouse drag and still pans when zoomed", async () => {
    const onStep = vi.fn();
    await act(async () =>
      root.render(
        <GraphicViewer svg={svg} width={12000} height={8000} alt="Map" onStep={onStep} />,
      ),
    );
    const viewport = region();
    viewport.setPointerCapture = vi.fn();
    const image = viewport.querySelector<HTMLElement>("[data-graphic-image]")!;
    function drag(target: Element, dx: number, dy: number, pointerType = "mouse") {
      function pointer(element: Element, type: string, x: number, y: number) {
        element.dispatchEvent(
          new PointerEvent(type, {
            pointerId: 1,
            pointerType,
            button: 0,
            clientX: x,
            clientY: y,
            bubbles: true,
            cancelable: true,
          }),
        );
      }
      pointer(target, "pointerdown", 250, 180);
      pointer(viewport, "pointermove", 250 + dx, 180 + dy);
      pointer(viewport, "pointerup", 250 + dx, 180 + dy);
    }
    await act(async () => {
      drag(image, -30, 0);
      drag(image, -80, 70);
      drag(viewport, -80, 0);
      drag(image, -80, 0, "touch");
    });
    expect(onStep).not.toHaveBeenCalled();
    expect(width()).toBeCloseTo(468);
    viewport.scrollLeft = 0;
    await act(async () => {
      drag(image, -80, 0);
      drag(image, 80, 0);
    });
    expect(onStep.mock.calls).toEqual([[1], [-1]]);
    await act(async () => button("actual").click());
    expect(width()).toBe(12000);
    const before = viewport.scrollLeft;
    await act(async () => drag(image, -80, 0));
    expect(viewport.scrollLeft).toBeGreaterThan(before);
    expect(onStep).toHaveBeenCalledTimes(2);
  });
  it("slides a dragged image to its neighbour, gives at an end, and steps at once without motion", async () => {
    vi.useFakeTimers();
    const onStep = vi.fn();
    const nextSvg = '<svg viewBox="0 0 12000 7999"></svg>';
    const otherSvg = '<svg viewBox="0 0 12000 7998"></svg>';
    const show = (graphic: string, edges: { previous?: string; next?: string }, stepping = true) =>
      act(async () =>
        root.render(
          <GraphicViewer
            svg={graphic}
            width={12000}
            height={8000}
            alt="Map"
            onStep={stepping ? onStep : undefined}
            stepEdges={edges}
          />,
        ),
      );
    const image = () => region().querySelector<HTMLElement>("[data-graphic-image]")!;
    const pointer = (type: string, x: number, pointerType = "mouse") => {
      const target = type === "pointerdown" ? image() : region();
      region().setPointerCapture = vi.fn();
      target.dispatchEvent(
        new PointerEvent(type, {
          pointerId: 1,
          pointerType,
          button: 0,
          clientX: x,
          clientY: 180,
          bubbles: true,
          cancelable: true,
        }),
      );
    };
    const dragOut = () =>
      act(async () => {
        pointer("pointerdown", 250);
        pointer("pointermove", 170);
        pointer("pointerup", 170);
      });
    try {
      await show(svg, { next: nextSvg });
      expect(image().hasAttribute("data-graphic-step-drag")).toBe(true);
      // The image follows the drag, then slides out before its neighbour is asked for.
      await act(async () => {
        pointer("pointerdown", 250);
        pointer("pointermove", 170);
      });
      expect(image().style.transform).toBe("translateX(-80px)");
      await act(async () => pointer("pointerup", 170));
      expect(image().style.transform).toBe("translateX(-500px)");
      expect(onStep).not.toHaveBeenCalled();
      await act(async () => vi.advanceTimersByTime(140));
      expect(onStep).toHaveBeenCalledWith(1);
      expect(image().style.transform).toBe("");

      // Only that neighbour slides in; another image shown meanwhile appears in place.
      await show(otherSvg, { previous: svg });
      expect(image().style.transition).toBe("");
      await show(nextSvg, { previous: svg });
      expect(image().style.transition).toBe("transform 200ms ease-out");
      expect(image().style.transform).toBe("");

      // Past the first image a drag gives only a little and settles back.
      await show(svg, { next: nextSvg });
      await act(async () => {
        pointer("pointerdown", 250);
        pointer("pointermove", 370);
      });
      expect(image().style.transform).toBe("translateX(40px)");
      await act(async () => pointer("pointerup", 370));
      expect(image().style.transform).toBe("");

      // A slide-out still running ends without a step on a new gesture or once stepping stops.
      await dragOut();
      await act(async () => pointer("pointerdown", 250));
      expect(image().style.transform).toBe("");
      // Lifted without moving it would be a click, which zooms.
      await act(async () => pointer("pointercancel", 250));
      await dragOut();
      // Stepping stops, as when a key shows another tab, then comes back before the slide ends.
      await show(svg, { next: nextSvg }, false);
      await show(svg, { next: nextSvg });
      await act(async () => vi.advanceTimersByTime(200));
      expect(image().style.transform).toBe("");
      expect(onStep).toHaveBeenCalledTimes(1);

      // A touch drag steps too; with motion off it steps at once.
      await show(svg, { next: nextSvg });
      document.documentElement.dataset.lcdMotion = "off";
      await act(async () => {
        pointer("pointerdown", 250, "touch");
        pointer("pointermove", 170, "touch");
        pointer("pointerup", 170, "touch");
      });
      expect(onStep).toHaveBeenCalledTimes(2);
      expect(image().style.transform).toBe("");
    } finally {
      delete document.documentElement.dataset.lcdMotion;
      vi.useRealTimers();
    }
  });
  it("does not turn the end of a pinch into a tap or a blank-space close", async () => {
    const close = vi.fn();
    await act(async () =>
      root.render(
        <GraphicViewer svg={svg} width={12000} height={8000} alt="Map" onBlankClick={close} />,
      ),
    );
    region().setPointerCapture = vi.fn();
    const image = region().querySelector<HTMLElement>("[data-graphic-image]")!;
    const pointer = (target: Element, type: string, id: number, x: number) =>
      target.dispatchEvent(
        new PointerEvent(type, {
          pointerId: id,
          pointerType: "touch",
          button: 0,
          clientX: x,
          clientY: 100,
          bubbles: true,
          cancelable: true,
        }),
      );
    await act(async () => {
      pointer(image, "pointerdown", 1, 100);
      pointer(image, "pointerdown", 2, 160);
      pointer(region(), "pointermove", 2, 180);
      pointer(region(), "pointermove", 2, 220);
      pointer(region(), "pointerup", 1, 100);
      pointer(region(), "pointerup", 2, 220);
    });
    expect(width()).toBeCloseTo(936);
    expect(close).not.toHaveBeenCalled();
  });
  it("upscales known SVGs when fitting while leaving small raster images at their natural size", async () => {
    await act(async () => root.render(<GraphicViewer src="/small.png" alt="Small" />));
    const image = host.querySelector("img")!;
    Object.defineProperties(image, {
      naturalWidth: { configurable: true, value: 120 },
      naturalHeight: { configurable: true, value: 80 },
    });
    await act(async () => image.dispatchEvent(new Event("load")));
    expect(width()).toBe(120);
    await act(async () => root.render(<GraphicViewer src="/small.png" alt="Small" isSvg />));
    expect(width()).toBeCloseTo(468);
    await act(async () =>
      root.render(
        <GraphicViewer
          svg='<svg viewBox="0 0 120 80"></svg>'
          width={120}
          height={80}
          alt="Vector"
        />,
      ),
    );
    expect(width()).toBeCloseTo(468);
  });
  it("fits within fractional content bounds despite rounded client dimensions", async () => {
    await act(async () =>
      root.render(<GraphicViewer svg={svg} width={12000} height={8000} alt="Map" />),
    );
    await act(async () => resize(499.5, 399.5));
    expect(width()).toBeCloseTo(467.5);
    await act(async () => resize(499.5, 179.5));
    expect(width()).toBeCloseTo(221.25);
    await act(async () => button("actual").click());
    await act(async () => resize(489.5, 169.5));
    expect(width()).toBe(12000);
    await act(async () => button("fit").click());
    await act(async () => resize(499.5, 179.5));
    expect(width()).toBeCloseTo(221.25);
  });
  it("keeps failed images explicit and disables their controls", async () => {
    await act(async () => root.render(<GraphicViewer src="/missing.png" alt="Missing" />));
    await act(async () => host.querySelector("img")!.dispatchEvent(new Event("error")));
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("imagePreviewUnavailable");
    expect(button("actual").disabled).toBe(true);
  });
});
