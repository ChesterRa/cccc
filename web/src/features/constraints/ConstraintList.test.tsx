// @vitest-environment happy-dom
import { createInstance } from "i18next";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { I18nextProvider, initReactI18next } from "react-i18next";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vite-plus/test";

import chatEn from "../../i18n/locales/en/chat.json";
import { ConstraintList } from "./ConstraintList";
import { constraintRows } from "./rows";
import type { ConstraintEntry } from "./entries";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const i18n = createInstance();
let host: HTMLDivElement;
let root: Root;

beforeAll(async () => {
  await i18n
    .use(initReactI18next)
    .init({
      lng: "en",
      defaultNS: "chat",
      resources: { en: { chat: chatEn } },
      interpolation: { escapeValue: false },
    });
});

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2027-01-20T07:00:00Z") });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.useRealTimers();
});

const entry = (index: number, text: string, more: Partial<ConstraintEntry> = {}) => ({
  id: `c${index}`,
  text,
  index,
  date: "",
  sourceEventId: "",
  ...more,
});
const ENTRIES: ConstraintEntry[] = [
  entry(0, "Older rule"),
  entry(1, "Recorded by hand", { date: "2027-01-05T03:00:00Z" }),
  entry(2, "Said in the chat", { date: "2026-12-28T03:00:00Z", sourceEventId: "ev" }),
];
const onOpenMessage = vi.fn();

function show(entries: ConstraintEntry[], removed: ConstraintEntry[] = [], readOnly = false) {
  act(() =>
    root.render(
      <I18nextProvider i18n={i18n}>
        <ConstraintList
          groupId="g"
          rows={constraintRows(entries, removed)}
          readOnly={readOnly}
          onOpenMessage={onOpenMessage}
        />
      </I18nextProvider>,
    ),
  );
}
const lines = () =>
  [...host.querySelectorAll("[data-goal-constraint]")].map((el) => el.textContent);

it("dates what it can, links only a known message, and never guesses a day", () => {
  show(ENTRIES);
  expect(lines()).toEqual([
    "Older ruleRemove",
    "Recorded by handJan 5Remove",
    "Said in the chatDec 28, 2026Remove",
  ]);
  const days = [...host.querySelectorAll("[data-constraint-day]")];
  expect(days.map((day) => day.tagName)).toEqual(["SPAN", "BUTTON"]);
  act(() => (days[1] as HTMLButtonElement).click());
  expect(onOpenMessage).toHaveBeenCalledExactlyOnceWith("ev");
});

it("keeps a withdrawn one in its place, even as the last one", () => {
  show([ENTRIES[0], { ...ENTRIES[2], index: 1 }], [ENTRIES[1]]);
  expect(lines()).toEqual([
    "Older ruleRemove",
    "Removed from constraints: Recorded by handUndo",
    "Said in the chatDec 28, 2026Remove",
  ]);
  show([], [ENTRIES[1]]);
  expect(lines()).toEqual(["Removed from constraints: Recorded by handUndo"]);
});

it("gives someone who may only look the words and the days", () => {
  show(ENTRIES, [], true);
  expect(lines()).toEqual(["Older rule", "Recorded by handJan 5", "Said in the chatDec 28, 2026"]);
  expect(host.querySelector("button")).toBeNull();
});

it("offers no way out of one it cannot name to the daemon", () => {
  show([entry(0, "From an older CCCC", { id: "" })]);
  expect(host.querySelector("button")).toBeNull();
});
