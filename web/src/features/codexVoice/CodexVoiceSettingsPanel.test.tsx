// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { CodexVoiceSettingsPanel } from "./CodexVoiceSettingsPanel";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
// Section bodies have their own tests; this file covers what Realtime calls holds.
const preferences = vi.hoisted(() => ({ active: [] as boolean[] }));
vi.mock("./useVoicePreferences", () => ({
  useVoicePreferences: (active: boolean) => {
    preferences.active.push(active);
    return {};
  },
}));
vi.mock("./CodexVoiceAudioSettings", () => ({
  CodexVoiceAudioSettings: () => <div data-section="service-and-voice" />,
}));
vi.mock("./CodexVoicePreferenceFields", () => ({
  CodexVoicePreferenceFields: ({ section }: { section: string }) => <div data-section={section} />,
}));

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  preferences.active = [];
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

it("lays out the call's service and voice, its preferences and announcements on one page", () => {
  act(() => root.render(<CodexVoiceSettingsPanel active controller={{} as never} />));
  expect(
    [...host.querySelectorAll<HTMLElement>("[data-section]")].map((s) => s.dataset.section),
  ).toEqual(["service-and-voice", "audio", "notifications"]);
  // No tabs inside: Chet's runtime has its own settings page.
  expect(host.querySelector('[role="tab"]')).toBeNull();
  expect(host.textContent).not.toContain("chet.runtime");
  expect(preferences.active.at(-1)).toBe(true);
});

it("reads preferences only while the page is shown", () => {
  act(() => root.render(<CodexVoiceSettingsPanel active={false} controller={{} as never} />));
  expect(preferences.active.at(-1)).toBe(false);
});
