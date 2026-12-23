// @vitest-environment happy-dom
import { Terminal } from "@xterm/xterm";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

import { leavesPasteToBrowser } from "./terminalPasteShortcut";

let terminal: Terminal;
let sent: string[];
let platform = "Win32";

beforeEach(() => {
  platform = "Win32";
  vi.spyOn(navigator, "platform", "get").mockImplementation(() => platform);
  const host = document.createElement("div");
  document.body.appendChild(host);
  terminal = new Terminal();
  terminal.open(host);
  terminal.attachCustomKeyEventHandler((event) => !leavesPasteToBrowser(event));
  sent = [];
  terminal.onData((data) => sent.push(data));
});

afterEach(() => {
  terminal.dispose();
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

/** Presses a key in the terminal and says whether the browser may still act on it. */
function press(init: KeyboardEventInit & { keyCode?: number }, type = "keydown"): boolean {
  const event = new KeyboardEvent(type, {
    key: "v",
    keyCode: 86,
    bubbles: true,
    cancelable: true,
    ...init,
  } as KeyboardEventInit);
  terminal.textarea!.dispatchEvent(event);
  return !event.defaultPrevented;
}

it.each([
  ["Win32", { ctrlKey: true }],
  ["Linux x86_64", { ctrlKey: true }],
  ["Win32", { ctrlKey: true, shiftKey: true, key: "V" }],
  ["Win32", { ctrlKey: true, key: "м" }],
  ["MacIntel", { metaKey: true }],
])("leaves the paste shortcut on %s to the browser: %o", (on, keys) => {
  platform = on;
  expect(press(keys)).toBe(true);
  expect(press(keys, "keyup")).toBe(true);
  expect(sent).toEqual([]);
});

it("lets each new press paste, and stops the repeats of a held key", () => {
  expect(press({ ctrlKey: true })).toBe(true);
  expect(press({ ctrlKey: true, repeat: true })).toBe(false);
  expect(press({ ctrlKey: true }, "keyup")).toBe(true);
  expect(press({ ctrlKey: true })).toBe(true);
  expect(sent).toEqual([]);
});

it("sends Ctrl+V to the program on Apple systems, where it does not paste", () => {
  platform = "MacIntel";
  expect(press({ ctrlKey: true })).toBe(false);
  expect(sent).toEqual(["\x16"]);
});

it.each([
  { ctrlKey: true, altKey: true },
  { metaKey: true },
  { ctrlKey: true, key: "b", keyCode: 66 },
])("does not take other keys for a paste: %o", (keys) => {
  expect(leavesPasteToBrowser(new KeyboardEvent("keydown", { key: "v", ...keys }))).toBe(false);
});
