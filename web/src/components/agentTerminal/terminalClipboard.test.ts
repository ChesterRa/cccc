// @vitest-environment happy-dom
import { Terminal } from "@xterm/xterm";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

const copied = vi.hoisted(() => ({ texts: [] as string[], works: true, ready: Promise.resolve() }));
vi.mock("../../utils/copy", () => ({
  copyTextToClipboard: async (text: string) => {
    await copied.ready;
    if (copied.works) copied.texts.push(text);
    return copied.works;
  },
}));

import { attachTerminalClipboard } from "./terminalClipboard";

let terminal: Terminal;
let detach: () => void;
let sent: string[];
let platform = "Win32";

beforeEach(async () => {
  platform = "Win32";
  copied.texts = [];
  copied.works = true;
  copied.ready = Promise.resolve();
  vi.spyOn(navigator, "platform", "get").mockImplementation(() => platform);
  const host = document.createElement("div");
  document.body.appendChild(host);
  terminal = new Terminal({ cols: 20, rows: 4 });
  terminal.open(host);
  detach = attachTerminalClipboard(terminal);
  sent = [];
  terminal.onData((data) => sent.push(data));
  await new Promise<void>((done) => terminal.write("hello", done));
});

afterEach(() => {
  detach();
  terminal.dispose();
  document.body.replaceChildren();
  vi.restoreAllMocks();
});

type Keys = KeyboardEventInit & { keyCode?: number };
const V: Keys = { key: "v", keyCode: 86 };
const C: Keys = { key: "c", keyCode: 67 };

/** Presses a key in the terminal and says whether the browser may still act on it. */
function press(keys: Keys, type = "keydown"): boolean {
  const event = new KeyboardEvent(type, { bubbles: true, cancelable: true, ...keys });
  terminal.textarea!.dispatchEvent(event);
  return !event.defaultPrevented;
}

const settled = () => new Promise((done) => setTimeout(done, 0));

it.each<[string, Keys]>([
  ["Win32", { ...V, ctrlKey: true }],
  ["Linux x86_64", { ...V, ctrlKey: true }],
  ["Win32", { ...V, ctrlKey: true, shiftKey: true, key: "V" }],
  ["Win32", { ...V, ctrlKey: true, key: "м" }],
  ["MacIntel", { ...V, metaKey: true }],
])("leaves the paste shortcut on %s to the browser: %o", (on, keys) => {
  platform = on;
  expect(press(keys)).toBe(true);
  expect(press(keys, "keyup")).toBe(true);
  expect(sent).toEqual([]);
});

it("lets each new press paste, and stops the repeats of a held key", () => {
  expect(press({ ...V, ctrlKey: true })).toBe(true);
  expect(press({ ...V, ctrlKey: true, repeat: true })).toBe(false);
  expect(press({ ...V, ctrlKey: true }, "keyup")).toBe(true);
  expect(press({ ...V, ctrlKey: true })).toBe(true);
  expect(sent).toEqual([]);
});

it("copies the selection once with Ctrl+C, and interrupts with the next one", async () => {
  terminal.select(0, 0, 5);
  press({ ...C, ctrlKey: true });
  press({ ...C, ctrlKey: true }, "keyup");
  await settled();
  expect(copied.texts).toEqual(["hello"]);
  expect(sent).toEqual([]);
  expect(terminal.hasSelection()).toBe(false);
  press({ ...C, ctrlKey: true });
  expect(copied.texts).toEqual(["hello"]);
  expect(sent).toEqual(["\x03"]);
});

it("does not interrupt while the keys that copied are still held", async () => {
  terminal.select(0, 0, 5);
  press({ ...C, ctrlKey: true });
  await settled();
  press({ ...C, ctrlKey: true, repeat: true });
  press({ ...C, ctrlKey: true, repeat: true });
  expect(copied.texts).toEqual(["hello"]);
  expect(sent).toEqual([]);
});

it("does not interrupt when Shift is let go first and C is still held", () => {
  press({ ...C, key: "C", ctrlKey: true, shiftKey: true });
  press({ ...C, ctrlKey: true, repeat: true });
  expect(sent).toEqual([]);
});

it("keeps text that was selected while the copy was still under way", async () => {
  let finish = () => {};
  copied.ready = new Promise<void>((done) => (finish = done));
  terminal.select(0, 0, 2);
  press({ ...C, ctrlKey: true });
  terminal.select(2, 0, 3);
  finish();
  await settled();
  expect(copied.texts).toEqual(["he"]);
  expect(terminal.getSelection()).toBe("llo");
});

it("still sends every repeat of a held Ctrl+C that copied nothing", () => {
  press({ ...C, ctrlKey: true });
  press({ ...C, ctrlKey: true, repeat: true });
  expect(sent).toEqual(["\x03", "\x03"]);
});

it("keeps the selection when copying fails", async () => {
  copied.works = false;
  terminal.select(0, 0, 5);
  press({ ...C, ctrlKey: true });
  await settled();
  expect(terminal.hasSelection()).toBe(true);
});

it("interrupts when only blank cells are selected", () => {
  terminal.select(8, 0, 4);
  expect(terminal.hasSelection()).toBe(true);
  press({ ...C, ctrlKey: true });
  expect(sent).toEqual(["\x03"]);
});

it("keeps Ctrl+Shift+C from the browser, with or without a selection", async () => {
  const keys = { ...C, key: "C", ctrlKey: true, shiftKey: true };
  expect(press(keys)).toBe(false);
  expect(copied.texts).toEqual([]);
  terminal.select(0, 0, 5);
  expect(press(keys)).toBe(false);
  await settled();
  expect(copied.texts).toEqual(["hello"]);
  expect(terminal.hasSelection()).toBe(true);
  expect(sent).toEqual([]);
});

it("copies by right-click only when there is text selected", async () => {
  const rightClick = () => {
    const event = new MouseEvent("contextmenu", { bubbles: true, cancelable: true });
    terminal.element!.dispatchEvent(event);
    return event.defaultPrevented;
  };
  expect(rightClick()).toBe(false);
  terminal.select(0, 0, 5);
  expect(rightClick()).toBe(true);
  await settled();
  expect(copied.texts).toEqual(["hello"]);
  expect(terminal.hasSelection()).toBe(true);
});

it("on Apple systems copies with Command and sends Ctrl+C and Ctrl+V to the program", async () => {
  platform = "MacIntel";
  terminal.select(0, 0, 5);
  press({ ...C, metaKey: true });
  await settled();
  expect(copied.texts).toEqual(["hello"]);
  expect(terminal.hasSelection()).toBe(true);
  press({ ...C, ctrlKey: true });
  press({ ...V, ctrlKey: true });
  expect(copied.texts).toEqual(["hello"]);
  expect(sent).toEqual(["\x03", "\x16"]);
});

it.each<Keys>([
  { ...V, ctrlKey: true, altKey: true },
  { ...V, metaKey: true },
  { key: "b", keyCode: 66, ctrlKey: true },
])("does not take other keys for a shortcut: %o", (keys) => {
  terminal.select(0, 0, 5);
  press(keys);
  expect(copied.texts).toEqual([]);
});
