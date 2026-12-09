// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it } from "vite-plus/test";
import { WorkViewComposerSlot } from "./WorkViewComposerSlot";
import { useUIStore } from "../../stores/useUIStore";

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;
let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  await act(async () => {
    useUIStore.getState().setGroupWorkView("g1", "messages");
    useUIStore.getState().setGroupWorkView("g2", "messages");
  });
});

it("keeps the same usable composer in both views and marks the view it sits in", async () => {
  await act(async () =>
    root.render(
      <WorkViewComposerSlot groupId="g1">
        <textarea data-composer />
      </WorkViewComposerSlot>,
    ),
  );
  const slot = () => host.querySelector<HTMLElement>("[data-work-view-composer]")!;
  const box = host.querySelector<HTMLTextAreaElement>("[data-composer]")!;
  expect(slot().dataset.workViewComposer).toBe("messages");
  box.value = "half-written";

  await act(async () => useUIStore.getState().setGroupWorkView("g1", "terminals"));
  expect(slot().dataset.workViewComposer).toBe("terminals");
  // Never hidden or inert: the terminal view collapses the composer instead.
  expect(slot().hidden).toBe(false);
  expect(slot().hasAttribute("inert")).toBe(false);
  box.focus();
  expect(document.activeElement).toBe(box);

  // Another Group's view leaves this Group's composer alone.
  await act(async () => useUIStore.getState().setGroupWorkView("g2", "messages"));
  expect(slot().dataset.workViewComposer).toBe("terminals");

  await act(async () => useUIStore.getState().setGroupWorkView("g1", "messages"));
  expect(slot().dataset.workViewComposer).toBe("messages");
  // Same element, never remounted: the draft is still there.
  expect(host.querySelector<HTMLTextAreaElement>("[data-composer]")).toBe(box);
  expect(box.value).toBe("half-written");
});
