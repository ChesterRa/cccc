// @vitest-environment happy-dom
import { act, useRef } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useUIStore } from "../../stores/useUIStore";
import { useTypeToFocusComposer } from "./useTypeToFocusComposer";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;
let composer: HTMLTextAreaElement;
let gear: HTMLButtonElement;
let desktop = { matches: true };
let previousUI: ReturnType<typeof useUIStore.getState>;

function Harness() {
  const ref = useRef<HTMLTextAreaElement>(null);
  useTypeToFocusComposer("g1", ref);
  return (
    <>
      <textarea ref={ref} defaultValue="draft" style={{ visibility: "visible" }} />
      <button data-app-settings-trigger type="button" />
      <button data-other-button type="button" />
      <input type="text" />
      <div role="log" className="chat-reading-scroller" tabIndex={-1}>
        Message content
      </div>
    </>
  );
}

// A real browser inserts the character. Here we only exercise who may take focus.
function press(
  target: HTMLElement,
  key: string,
  options: KeyboardEventInit & { trusted?: boolean; keyCode?: number } = {},
): KeyboardEvent {
  const { trusted = true, keyCode = 0, ...init } = options;
  const event = new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...init });
  Object.defineProperties(event, { isTrusted: { value: trusted }, keyCode: { value: keyCode } });
  target.dispatchEvent(event);
  return event;
}

beforeEach(() => {
  previousUI = useUIStore.getState();
  useUIStore.setState({
    activeTab: "chat",
    chatSessions: {},
    chatObscuringViews: 0,
    isSmallScreen: false,
    workspaceFileViewerGroupId: "",
  });
  desktop = { matches: true };
  vi.spyOn(window, "matchMedia").mockReturnValue(desktop as MediaQueryList);
  const rects = [new DOMRect(0, 0, 8, 8)];
  vi.spyOn(HTMLElement.prototype, "getClientRects").mockReturnValue(
    Object.assign(rects, { item: (index: number) => rects[index] ?? null }),
  );
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  act(() => root.render(<Harness />));
  composer = host.querySelector("textarea")!;
  gear = host.querySelector("[data-app-settings-trigger]")!;
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  useUIStore.setState(previousUI);
  vi.restoreAllMocks();
});

it("gives the browser the composer and its selection for the first character", () => {
  composer.setSelectionRange(1, 3);
  gear.focus();
  const event = press(gear, "#", { shiftKey: true });
  expect(document.activeElement).toBe(composer);
  expect([composer.selectionStart, composer.selectionEnd]).toEqual([1, 3]);
  expect(composer.value).toBe("draft");
  expect(event.defaultPrevented).toBe(false);

  composer.blur();
  press(document.body, "x");
  expect(document.activeElement).toBe(composer);
});

it("routes typing from the search button after returning from search", () => {
  const trigger = document.createElement("button");
  trigger.dataset.messageSearchTrigger = "";
  host.append(trigger);
  trigger.focus();
  press(trigger, "x");
  expect(document.activeElement).toBe(composer);
});

it("leaves another control and input in charge of their own keys", () => {
  const otherButton = host.querySelector<HTMLButtonElement>("[data-other-button]")!;
  const otherInput = host.querySelector("input")!;
  for (const control of [otherButton, otherInput]) {
    control.focus();
    press(control, "x");
    expect(document.activeElement).toBe(control);
  }
});

it("routes typing from the message log without taking its navigation or text selection", () => {
  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  log.focus();
  press(log, "PageDown");
  expect(document.activeElement).toBe(log);

  const selection = document.getSelection()!;
  const range = document.createRange();
  range.selectNodeContents(log);
  selection.addRange(range);
  press(log, "x");
  expect(document.activeElement).toBe(log);

  selection.removeAllRanges();
  press(log, "x");
  expect(document.activeElement).toBe(composer);
});

it("routes typing from chat with a side panel open without taking the panel's keys", () => {
  const panel = document.createElement("section");
  panel.dataset.resourcePanel = "";
  const panelControl = document.createElement("button");
  panel.append(panelControl);
  host.append(panel);

  panelControl.focus();
  press(panelControl, "x");
  expect(document.activeElement).toBe(panelControl);

  const log = host.querySelector<HTMLElement>('[role="log"]')!;
  log.focus();
  press(log, "x");
  expect(document.activeElement).toBe(composer);

  useUIStore.getState().setWorkspaceFileViewerGroupId("g1");
  log.focus();
  press(log, "x");
  expect(document.activeElement).toBe(log);
});

it("leaves activation, shortcuts, IME, and canceled events with their owner", () => {
  gear.focus();
  press(gear, "Enter");
  press(gear, " ");
  press(gear, "x", { ctrlKey: true });
  press(gear, "x", { altKey: true });
  press(gear, "x", { metaKey: true });
  press(gear, "x", { isComposing: true });
  press(gear, "x", { keyCode: 229 });
  press(gear, "x", { trusted: false });
  gear.addEventListener("keydown", (event) => event.preventDefault(), { once: true });
  press(gear, "x");
  expect(document.activeElement).toBe(gear);
});

it("keeps the focus outside the composer while a keyboard surface is open", () => {
  const menu = document.createElement("div");
  menu.setAttribute("role", "menu");
  menu.style.visibility = "visible";
  host.append(menu);
  press(document.body, "x");
  expect(document.activeElement).toBe(document.body);

  menu.hidden = true;
  press(document.body, "x");
  expect(document.activeElement).toBe(composer);
});

it("keeps narrow or touch screens, terminal views, and unavailable composers out of the handoff", () => {
  gear.focus();
  desktop.matches = false;
  press(gear, "x");
  expect(document.activeElement).toBe(gear);

  desktop.matches = true;
  useUIStore.getState().setGroupWorkView("g1", "terminals");
  press(gear, "x");
  expect(document.activeElement).toBe(gear);

  useUIStore.getState().setGroupWorkView("g1", "messages");
  composer.readOnly = true;
  press(gear, "x");
  expect(document.activeElement).toBe(gear);
});
