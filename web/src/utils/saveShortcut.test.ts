// @vitest-environment happy-dom
import type { KeyboardEvent } from "react";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { isSaveShortcut, pressOnSaveShortcut } from "./saveShortcut";

const keys = (init: Partial<Parameters<typeof isSaveShortcut>[0]> & { composing?: boolean }) => ({
  key: "Enter",
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  keyCode: 13,
  nativeEvent: { isComposing: init.composing },
  ...init,
});

afterEach(() => document.body.replaceChildren());

it("takes Ctrl+Enter and Command+Enter, and nothing an input method or another key means", () => {
  expect(isSaveShortcut(keys({ ctrlKey: true }))).toBe(true);
  expect(isSaveShortcut(keys({ metaKey: true }))).toBe(true);
  expect(isSaveShortcut(keys({}))).toBe(false);
  expect(isSaveShortcut(keys({ ctrlKey: true, shiftKey: true }))).toBe(false);
  expect(isSaveShortcut(keys({ ctrlKey: true, altKey: true }))).toBe(false);
  expect(isSaveShortcut(keys({ ctrlKey: true, key: "s" }))).toBe(false);
  expect(isSaveShortcut(keys({ ctrlKey: true, composing: true }))).toBe(false);
  expect(isSaveShortcut(keys({ ctrlKey: true, keyCode: 229 }))).toBe(false);
});

function form() {
  const root = document.createElement("section");
  root.innerHTML =
    '<textarea></textarea><button data-save></button><button aria-expanded="true"><span></span></button>';
  document.body.append(root);
  const save = root.querySelector<HTMLButtonElement>("[data-save]")!;
  const clicked = vi.fn();
  save.addEventListener("click", clicked);
  const press = (target: Element, init: Partial<KeyboardEvent> = {}) => {
    const event = {
      ...keys({ ctrlKey: true }),
      repeat: false,
      target,
      currentTarget: root,
      preventDefault: vi.fn(),
      stopPropagation: vi.fn(),
      ...init,
    };
    pressOnSaveShortcut("[data-save]")(event as unknown as KeyboardEvent<HTMLElement>);
    return event;
  };
  return { root, save, clicked, press };
}

it("presses the form's Save key once and keeps the field's own Enter from running", () => {
  const { root, clicked, press } = form();
  const event = press(root.querySelector("textarea")!);
  expect(clicked).toHaveBeenCalledOnce();
  expect(event.preventDefault).toHaveBeenCalledOnce();
  expect(event.stopPropagation).toHaveBeenCalledOnce();

  // A held key is swallowed too, but saves nothing more.
  const held = press(root.querySelector("textarea")!, { repeat: true });
  expect(clicked).toHaveBeenCalledOnce();
  expect(held.stopPropagation).toHaveBeenCalledOnce();
});

it("does nothing a disabled Save key would not do", () => {
  const { root, save, clicked, press } = form();
  save.disabled = true;
  const event = press(root.querySelector("textarea")!);
  expect(clicked).not.toHaveBeenCalled();
  expect(event.preventDefault).toHaveBeenCalledOnce();
});

it("leaves the keys to an open list and to a popup outside the form", () => {
  const { root, clicked, press } = form();
  const inList = press(root.querySelector("[aria-expanded] span")!);
  const outside = document.createElement("input");
  document.body.append(outside);
  const inPopup = press(outside);
  expect(clicked).not.toHaveBeenCalled();
  expect(inList.preventDefault).not.toHaveBeenCalled();
  expect(inPopup.stopPropagation).not.toHaveBeenCalled();

  // Plain Enter is the field's own.
  const plain = press(root.querySelector("textarea")!, { ctrlKey: false });
  expect(plain.preventDefault).not.toHaveBeenCalled();
});
