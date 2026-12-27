// @vitest-environment happy-dom
import { act, Suspense, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useUIStore } from "../stores/useUIStore";
import { lazyPart } from "../utils/lazyPart";
import { WindowNotLoaded } from "./PartNotLoaded";

const mocks = vi.hoisted(() => ({
  bring: vi.fn<() => Promise<"reloading" | "unreachable" | "held">>(),
  refresh: vi.fn(),
}));
vi.mock("../features/connect/reloadPage", () => ({
  reloadForFailedPart: mocks.bring,
  reloadPageOnRequest: mocks.refresh,
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("./LazyModalFallback", () => ({ LazyModalFallback: () => <i>loading window</i> }));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
const cutOff = () =>
  Promise.reject(new TypeError("Failed to fetch dynamically imported module: /ui/x.js"));
let host: HTMLDivElement;
let root: Root;
let shown = true;

async function render(node: ReactNode) {
  await act(async () => root.render(<Suspense fallback="...">{node}</Suspense>));
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  shown = true;
  vi.spyOn(Element.prototype, "getClientRects").mockImplementation(
    () => (shown ? [{}] : []) as unknown as DOMRectList,
  );
  useUIStore.setState({ errorMsg: "", notice: null });
  host = document.body.appendChild(document.createElement("div"));
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it("keeps the page around a part that cannot load, and goes on asking only while it is in view", async () => {
  const Terminal = lazyPart<() => ReactNode>(cutOff);
  mocks.bring.mockResolvedValue("unreachable");
  await render(
    <>
      <textarea defaultValue="half a sentence" />
      <Terminal />
    </>,
  );
  expect(host.querySelector("textarea")?.value).toBe("half a sentence");
  expect(host.textContent).toContain("partUnreachable");
  // Pressing it now would bring the browser's error page.
  expect(host.querySelector("button")).toBeNull();
  await act(async () => vi.advanceTimersByTimeAsync(3_000));
  expect(mocks.bring).toHaveBeenCalledTimes(2);

  shown = false;
  await act(async () => vi.advanceTimersByTimeAsync(30_000));
  expect(mocks.bring).toHaveBeenCalledTimes(2);
  shown = true;
  mocks.bring.mockResolvedValue("held");
  await act(async () => vi.advanceTimersByTimeAsync(3_000));
  expect(host.textContent).toContain("partNeedsRefresh");
  await act(async () => host.querySelector("button")!.click());
  expect(mocks.refresh).toHaveBeenCalledWith("webUpdateReloadConfirm");
});

it.each(["unreachable", "held"] as const)(
  "closes a window that did not load and says why (%s)",
  async (result) => {
    const Settings = lazyPart<(props: { isOpen: boolean; onClose: () => void }) => ReactNode>(
      cutOff,
      WindowNotLoaded,
    );
    const onClose = vi.fn();
    let answer = (_: "unreachable" | "held") => {};
    mocks.bring.mockReturnValue(new Promise((resolve) => (answer = resolve)));
    await render(<Settings isOpen={false} onClose={onClose} />);
    expect(mocks.bring).not.toHaveBeenCalled();
    await render(<Settings isOpen onClose={onClose} />);
    expect(host.textContent).toBe("loading window");
    await act(async () => answer(result));
    expect(onClose).toHaveBeenCalledTimes(1);
    const { errorMsg, notice } = useUIStore.getState();
    if (result === "unreachable") {
      expect([errorMsg, notice]).toEqual(["partUnreachable", null]);
    } else {
      expect(notice).toMatchObject({ message: "partNeedsRefresh", actionLabel: "refreshPage" });
      notice!.onAction!();
      expect(mocks.refresh).toHaveBeenCalledWith("webUpdateReloadConfirm");
    }
  },
);

it("leaves any other failure to the error page", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {});
  const Broken = lazyPart<() => ReactNode>(() => Promise.reject(new Error("a bug of ours")));
  await expect(render(<Broken />)).rejects.toThrow("a bug of ours");
  expect(mocks.bring).not.toHaveBeenCalled();
});
