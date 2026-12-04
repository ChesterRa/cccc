// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

const runtime = vi.hoisted(() => ({ needsTest: false, test: vi.fn() }));
vi.mock("../../../features/pageSound/controller", () => ({
  usePageSoundRuntime: () => ({ leader: false, needsTest: runtime.needsTest }),
  testPageSound: runtime.test,
}));
const support = vi.hoisted(() => ({
  value: "supported" as "supported" | "insecure" | "unsupported",
}));
vi.mock("../../../features/pageSound/support", () => ({ pageSoundSupport: () => support.value }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

import { PageSoundSection } from "./PageSoundSection";
import {
  PAGE_SOUND_STORAGE_KEY,
  pageSoundPreference,
  resetPageSoundPreferenceForTests,
} from "../../../stores/pageSound";

let host: HTMLDivElement;
let root: Root;

async function render() {
  await act(async () => root.render(<PageSoundSection />));
}
const radio = (value: string) =>
  host.querySelector<HTMLInputElement>(`input[name="page-sound-level"][value="${value}"]`)!;
const status = () => host.querySelector('[role="status"]')?.textContent ?? null;

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  localStorage.clear();
  resetPageSoundPreferenceForTests();
  runtime.needsTest = false;
  runtime.test.mockReset();
  support.value = "supported";
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("starts off and saves the chosen level for this browser", async () => {
  await render();
  expect(radio("off").checked).toBe(true);
  expect(status()).toBeNull();
  await act(async () => radio("requests_only").click());
  expect(radio("requests_only").checked).toBe(true);
  expect(localStorage.getItem(PAGE_SOUND_STORAGE_KEY)).toBe("requests_only");
  await act(async () => host.querySelector<HTMLButtonElement>("button")!.click());
  expect(runtime.test).toHaveBeenCalledOnce();
});

it("asks for a test only while a level is on", async () => {
  runtime.needsTest = true;
  await render();
  expect(status()).toBeNull();
  await act(async () => radio("all").click());
  expect(status()).toBe("notifications.pageSound.needsTest");
});

it("explains an address or browser that cannot play, and changes nothing", async () => {
  support.value = "insecure";
  await render();
  expect(status()).toBe("notifications.pageSound.insecure");
  await act(async () => radio("all").click());
  await act(async () => host.querySelector<HTMLButtonElement>("button")!.click());
  expect(radio("off").checked).toBe(true);
  expect(localStorage.getItem(PAGE_SOUND_STORAGE_KEY)).toBeNull();
  expect(runtime.test).not.toHaveBeenCalled();

  support.value = "supported";
  vi.spyOn(localStorage, "getItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  resetPageSoundPreferenceForTests();
  await act(async () => root.unmount());
  root = createRoot(host);
  await render();
  expect(pageSoundPreference().storage).toBe(false);
  expect(status()).toBe("notifications.pageSound.unsupported");
  vi.restoreAllMocks();
});
