// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import {
  type AttachmentPreviewItem,
  attachmentSetKey,
  useAttachmentPreviewStore,
} from "../../stores/useAttachmentPreviewStore";
import { useResourcePanelStore } from "../../stores/useResourcePanelStore";
import { useUIStore } from "../../stores/useUIStore";
import { AttachmentLightbox } from "./AttachmentLightbox";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
// What the attachment looks like is the panel's own view; this checks the frame around it.
vi.mock("../resourcePanel/views/AttachmentResourceView", () => ({
  AttachmentResourceView: (props: { resourceKey: string; active: boolean; title: string }) => (
    <div data-view={props.resourceKey} data-active={String(props.active)} tabIndex={0}>
      {props.title}
    </div>
  ),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const item = (index: number, media: "image" | "pdf" | "video"): AttachmentPreviewItem => ({
  resource: {
    kind: "attachment",
    messageKey: "m1",
    eventId: "m1",
    index,
    blobGroupId: "g1",
    blobPath: `state/blobs/${index}`,
    media,
    isSvg: false,
  },
  title: `file-${index}`,
});
const items = [item(0, "video"), item(2, "pdf"), item(4, "image")];

let root: Root;
let host: HTMLDivElement;
let opener: HTMLButtonElement;

beforeEach(() => {
  useUIStore.setState({ chatObscuringViews: 0 });
  useAttachmentPreviewStore.setState({ sets: {}, viewing: null });
  useResourcePanelStore.setState({ groups: {}, shownGroupId: "" });
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    callback(0);
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
  // The message's attachment control that opens the preview.
  opener = document.createElement("button");
  document.body.append(opener);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  opener.remove();
  vi.unstubAllGlobals();
});

const render = (groupId = "g1", canOpenInPanel = true) =>
  act(() =>
    root.render(
      <AttachmentLightbox groupId={groupId} isDark={false} canOpenInPanel={canOpenInPanel} />,
    ),
  );
const show = (index: number) => {
  opener.focus();
  act(() => useAttachmentPreviewStore.getState().view("g1", "m1", items, index));
  render();
};
const position = () => document.querySelector("[data-attachment-position]")?.textContent;
const key = (target: Element, init: KeyboardEventInit) =>
  act(() => {
    target.dispatchEvent(new KeyboardEvent("keydown", { bubbles: true, ...init }));
  });

it("steps with the keys and the arrows, stopping at either end", () => {
  show(0);
  const previous = document.querySelector('[data-attachment-step="previous"]')!;
  const next = document.querySelector<HTMLButtonElement>('[data-attachment-step="next"]')!;
  // The keys stand on either side of the attachment; where it stands goes beside its name.
  const body = document.querySelector("[data-media-body]")!;
  expect(
    [...body.children].map((child) => child.getAttribute("data-media-step") ?? "view"),
  ).toEqual(["previous", "view", "next"]);
  expect(document.querySelector("[data-media-title] [data-attachment-position]")).not.toBeNull();
  expect(position()).toBe("1/3");
  expect(previous.getAttribute("aria-disabled")).toBe("true");
  // The clicked video plays by itself; one reached by stepping waits.
  expect(document.querySelector("[data-view]")?.getAttribute("data-active")).toBe("true");

  act(() => next.click());
  expect(position()).toBe("2/3");
  expect(document.querySelector("[data-view]")?.getAttribute("data-view")).toBe("attachment:m1:2");

  key(next, { key: "ArrowRight" });
  expect(position()).toBe("3/3");
  expect(next.getAttribute("aria-disabled")).toBe("true");
  key(next, { key: "ArrowRight" });
  act(() => next.click());
  expect(position()).toBe("3/3");

  // A modified arrow belongs to the browser.
  key(next, { key: "ArrowLeft", altKey: true });
  expect(position()).toBe("3/3");
  key(next, { key: "ArrowLeft" });
  key(next, { key: "ArrowLeft" });
  expect(position()).toBe("1/3");
  expect(document.querySelector("[data-view]")?.getAttribute("data-active")).toBe("false");
});

it("leaves the arrows to a document or video, but steps from an image", () => {
  show(2);
  const view = () => document.querySelector("[data-view]")!;
  key(view(), { key: "ArrowRight" });
  expect(position()).toBe("2/3");
  act(() => document.querySelector<HTMLButtonElement>('[data-attachment-step="next"]')!.click());
  expect(position()).toBe("3/3");
  key(view(), { key: "ArrowLeft" });
  expect(position()).toBe("2/3");
});

it("keeps stepping with the arrows after a step removed the focused view", () => {
  show(4);
  expect(position()).toBe("3/3");
  const view = document.querySelector<HTMLElement>("[data-view]")!;
  act(() => view.focus());
  key(view, { key: "ArrowLeft" });
  expect(position()).toBe("2/3");
  expect(view.isConnected).toBe(false);
  // The image's view is gone with its focus; the dialog's first control takes it, so the next
  // arrow arrives and Tab keeps its place in the dialog's order.
  const dialog = document.querySelector('[role="dialog"]')!;
  expect(document.activeElement).not.toBe(dialog);
  expect(dialog.contains(document.activeElement)).toBe(true);
  key(document.activeElement!, { key: "ArrowLeft" });
  expect(position()).toBe("1/3");
});

it("closes with Esc and gives focus back to what opened it", () => {
  show(0);
  act(() => document.querySelector<HTMLButtonElement>('[data-attachment-step="next"]')!.click());
  key(document.querySelector('[data-attachment-step="next"]')!, { key: "Escape" });
  expect(useAttachmentPreviewStore.getState().viewing).toBeNull();
  expect(document.querySelector("[data-media-lightbox]")).toBeNull();
  expect(document.activeElement).toBe(opener);
});

it("moves the attachment into a panel tab, keeping the message's list for the reader", () => {
  show(2);
  act(() => document.querySelector<HTMLButtonElement>("[data-attachment-open-in-panel]")!.click());
  const panel = useResourcePanelStore.getState().groups.g1;
  expect(panel.tabs.map((tab) => tab.key)).toEqual(["attachment:m1:2"]);
  expect(panel.open).toBe(true);
  expect(useAttachmentPreviewStore.getState().viewing).toBeNull();
  expect(useAttachmentPreviewStore.getState().sets[attachmentSetKey("g1", "m1")]).toHaveLength(3);
  expect(document.querySelector("[data-media-lightbox]")).toBeNull();
});

it("closes when another conversation is shown", () => {
  show(0);
  render("g2");
  expect(useAttachmentPreviewStore.getState().viewing).toBeNull();
  expect(document.querySelector("[data-media-lightbox]")).toBeNull();
});

it("offers no panel key where the panel would cover the messages too", () => {
  show(0);
  render("g1", false);
  expect(document.querySelector("[data-attachment-open-in-panel]")).toBeNull();
});

const touch = (target: Element, type: string, points: Array<[number, number]>, ended = points) =>
  act(() => {
    const event = new Event(type, { bubbles: true });
    const list = (pairs: Array<[number, number]>) =>
      pairs.map(([clientX, clientY]) => ({ clientX, clientY }));
    Object.defineProperties(event, {
      touches: { value: type === "touchend" ? [] : list(points) },
      changedTouches: { value: list(ended) },
    });
    target.dispatchEvent(event);
  });
const swipe = (target: Element, from: [number, number], to: [number, number]) => {
  touch(target, "touchstart", [from]);
  touch(target, "touchend", [], [to]);
};

it("steps on a sideways swipe over the attachment, and leaves other touches alone", () => {
  show(0);
  const view = () => document.querySelector("[data-media-content] [data-view]")!;
  swipe(view(), [300, 400], [200, 410]);
  expect(position()).toBe("2/3");
  swipe(view(), [200, 400], [300, 390]);
  expect(position()).toBe("1/3");
  // At the first attachment there is nothing before it.
  swipe(view(), [200, 400], [320, 400]);
  expect(position()).toBe("1/3");
  // Short, mostly vertical, or two-finger movements are the content's.
  swipe(view(), [300, 400], [260, 400]);
  swipe(view(), [300, 400], [220, 520]);
  touch(view(), "touchstart", [
    [300, 400],
    [200, 400],
  ]);
  touch(view(), "touchend", [], [[100, 400]]);
  expect(position()).toBe("1/3");
});

it("treats a second finger outside the attachment as a pinch", () => {
  show(0);
  const view = document.querySelector("[data-media-content] [data-view]")!;
  touch(view, "touchstart", [[300, 400]]);
  touch(document.body, "touchstart", [
    [300, 400],
    [100, 40],
  ]);
  touch(view, "touchend", [], [[100, 400]]);
  expect(position()).toBe("1/3");
});

it("leaves a swipe to an image whose own drag steps it", () => {
  show(0);
  const view = document.querySelector<HTMLElement>("[data-media-content] [data-view]")!;
  view.setAttribute("data-graphic-step-drag", "");
  swipe(view, [300, 400], [150, 400]);
  expect(position()).toBe("1/3");
});

it("leaves a swipe to content that pans sideways", () => {
  show(0);
  const view = document.querySelector<HTMLElement>("[data-media-content] [data-view]")!;
  view.style.overflowX = "auto";
  Object.defineProperties(view, {
    scrollWidth: { configurable: true, value: 900 },
    clientWidth: { configurable: true, value: 390 },
  });
  swipe(view, [300, 400], [150, 400]);
  expect(position()).toBe("1/3");
});
