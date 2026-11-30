// @vitest-environment happy-dom
import { act, useEffect } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it } from "vite-plus/test";
import { Button } from "./button";

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

function childShapes(button: Element) {
  return Array.from(button.childNodes).map((node) =>
    node.nodeType === Node.TEXT_NODE ? `#text(${node.textContent})` : node.nodeName.toLowerCase(),
  );
}

describe("Button text runs", () => {
  it("puts a text-only label in one span so the press rule can move it", async () => {
    await act(async () => root.render(<Button>Save</Button>));
    const button = host.querySelector("button")!;
    expect(childShapes(button)).toEqual(["span"]);
    expect(button.textContent).toBe("Save");
  });

  it("joins adjacent text runs into one span and leaves elements as they are", async () => {
    const count = 3;
    await act(async () =>
      root.render(
        <Button>
          <svg data-icon="" /> {count} items
        </Button>,
      ),
    );
    const button = host.querySelector("button")!;
    expect(childShapes(button)).toEqual(["svg", "span"]);
    expect(button.querySelector("span")?.textContent).toBe(" 3 items");
  });

  it("keeps a whitespace-only run bare so it adds no flex item", async () => {
    await act(async () =>
      root.render(
        <Button>
          <svg data-icon="" /> <svg data-icon="" />
        </Button>,
      ),
    );
    expect(childShapes(host.querySelector("button")!)).toEqual(["svg", "#text( )", "svg"]);
  });

  it("keeps a child mounted when its label appears and goes", async () => {
    let mounts = 0;
    function Spinner() {
      useEffect(() => {
        mounts += 1;
      }, []);
      return <i data-spinner="" />;
    }
    const render = (label: string | null) =>
      act(async () =>
        root.render(
          <Button>
            <Spinner />
            {label}
          </Button>,
        ),
      );
    await render(null);
    await render("Loading");
    await render(null);
    expect(mounts).toBe(1);
    expect(childShapes(host.querySelector("button")!)).toEqual(["i"]);
  });
});
