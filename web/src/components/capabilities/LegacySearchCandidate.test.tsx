// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

import * as api from "../../services/api";
import { CapabilityPicker } from "../CapabilityPicker";
import { CapabilityCenterWorkspace } from "./CapabilityCenterWorkspace";

vi.mock("../../services/api", () => ({
  fetchCapabilityOverview: vi.fn(),
  fetchGroupCapabilityState: vi.fn(),
  fetchGroup: vi.fn(),
  enableGroupCapability: vi.fn(),
}));

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }),
}));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const legacy = {
  capability_id: "skill:test:old",
  kind: "skill",
  name: "Old search result",
  source_id: "skillsmp_remote",
  source_uri: "https://example.test/skill",
  qualification_status: "qualified",
  enable_supported: true,
  autoload_candidate: true,
  legacy_search_unverified: true,
};

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  vi.mocked(api.fetchCapabilityOverview).mockResolvedValue({
    ok: true,
    result: { items: [legacy], total_count: 1, has_more: false },
  } as never);
  vi.mocked(api.fetchGroupCapabilityState).mockResolvedValue({
    ok: true,
    result: { enabled_capabilities: [legacy.capability_id] },
  } as never);
  vi.mocked(api.fetchGroup).mockResolvedValue({
    ok: true,
    result: { group: { group_id: "g-demo", title: "Demo" } },
  } as never);
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.clearAllMocks();
});

async function openLibraryRow(name = "Old search result") {
  await act(async () => root.render(<CapabilityCenterWorkspace isOpen groupId="g-demo" />));
  const library = [...host.querySelectorAll("button")].find((button) =>
    button.textContent?.includes("capabilityCenter.sections.library.label"),
  );
  await act(async () => library?.click());
  const row = [...host.querySelectorAll<HTMLElement>('[role="button"]')].find((item) =>
    item.textContent?.includes(name),
  );
  await act(async () => row?.click());
  expect(host.querySelector("[data-capability-detail-page]")).not.toBeNull();
}

async function setSearch(input: HTMLInputElement, value: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, value);
  input.dispatchEvent(new Event("input", { bubbles: true }));
}

it("keeps an enabled legacy result manageable, but shows its unverified status", async () => {
  await act(async () => root.render(<CapabilityCenterWorkspace isOpen groupId="g-demo" />));
  // The page opens on the recommendations; this old result is listed under Skills.
  const library = [...host.querySelectorAll("button")].find((button) =>
    button.textContent?.includes("capabilityCenter.sections.library.label"),
  );
  await act(async () => library?.click());

  expect(host.textContent).toContain("Old search result");
  expect(host.textContent).toContain("capabilityCenter.status.enabled");
  expect(host.textContent).toContain("capabilityCenter.status.legacySearchUnverified");
  expect(host.textContent).not.toContain("qualified");
  expect(host.textContent).not.toContain("capabilityCenter.status.ready");

  const row = [...host.querySelectorAll<HTMLElement>('[role="button"]')].find((item) =>
    item.textContent?.includes("Old search result"),
  );
  await act(async () => row?.click());
  expect(host.querySelector("[data-capability-detail-page]")).not.toBeNull();
  expect(host.textContent).toContain("capabilityCenter.library.backToList");
});

it("marks the old result in the assignment picker without preventing removal", async () => {
  const onChange = vi.fn();
  await act(async () =>
    root.render(
      <CapabilityPicker isDark={false} value={[legacy.capability_id]} onChange={onChange} />,
    ),
  );

  expect(host.textContent).toContain("capabilityCenter.status.legacySearchUnverified");
  const checkbox = host.querySelector<HTMLInputElement>('input[type="checkbox"]');
  expect(checkbox?.checked).toBe(true);
  expect(checkbox?.disabled).toBe(false);
  await act(async () => checkbox?.click());
  expect(onChange).toHaveBeenCalledWith([]);
});

it("shows server matches from use cases after the search response arrives", async () => {
  const checklist = {
    capability_id: "skill:test:quality",
    kind: "skill",
    name: "Delivery checklist",
    description_short: "Check an analysis before sharing it",
    source_id: "manual_import",
    use_when: ["Review data and validation results before delivery"],
    qualification_status: "qualified",
    enable_supported: true,
  };
  vi.mocked(api.fetchCapabilityOverview).mockImplementation(
    async ({ query } = {}) =>
      ({
        ok: true,
        result: { items: query ? [checklist] : [legacy], total_count: 1, has_more: false },
      }) as never,
  );
  await act(async () => root.render(<CapabilityCenterWorkspace isOpen groupId="g-demo" />));
  const library = [...host.querySelectorAll("button")].find((button) =>
    button.textContent?.includes("capabilityCenter.sections.library.label"),
  );
  await act(async () => library?.click());
  const input = host.querySelector<HTMLInputElement>(
    'input[placeholder="capabilityCenter.searchPlaceholder"]',
  )!;

  vi.useFakeTimers();
  try {
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(
        input,
        "data validation",
      );
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    // Until the server answers, typing still filters the previous list immediately.
    expect(host.textContent).not.toContain("Old search result");
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });
    expect(api.fetchCapabilityOverview).toHaveBeenLastCalledWith(
      expect.objectContaining({ query: "data validation" }),
    );
    // The words are in use_when and are not adjacent; the narrow local matcher
    // must not hide the server's successful result in either list layout.
    expect(host.textContent).toContain("Delivery checklist");
    expect(host.querySelectorAll('[role="button"]')).not.toHaveLength(0);
  } finally {
    vi.useRealTimers();
  }
});

it("returns focus to the row after leaving the phone detail page", async () => {
  await openLibraryRow();
  const row = host.querySelector<HTMLElement>(
    `[data-capability-row-id="${legacy.capability_id}"]`,
  )!;
  const back = [...host.querySelectorAll<HTMLButtonElement>("button")].find((button) =>
    button.textContent?.includes("capabilityCenter.library.backToList"),
  )!;
  await act(async () => back.click());
  await act(async () => {
    await new Promise((resolve) => requestAnimationFrame(resolve));
  });
  expect(host.querySelector("[data-capability-detail-page]")).toBeNull();
  expect(document.activeElement).toBe(row);
});

it("returns to the library list when the only search match disappears", async () => {
  vi.mocked(api.fetchCapabilityOverview).mockImplementation(
    async ({ query, sourceId } = {}) =>
      ({
        ok: true,
        result: {
          items: !sourceId && query !== "missing" ? [legacy] : [],
          total_count: !sourceId && query !== "missing" ? 1 : 0,
          has_more: false,
        },
      }) as never,
  );
  await openLibraryRow();
  const input = host.querySelector<HTMLInputElement>(
    'input[placeholder="capabilityCenter.searchPlaceholder"]',
  )!;
  vi.useFakeTimers();
  try {
    await act(async () => setSearch(input, "old"));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });
    expect(host.querySelector("[data-capability-detail-page]")).not.toBeNull();
    await act(async () => setSearch(input, "missing"));
    await act(async () => {
      await vi.advanceTimersByTimeAsync(250);
    });
    expect(host.querySelector("[data-capability-detail-page]")).toBeNull();
    expect(host.textContent).toContain("capabilityCenter.noCapabilities");
  } finally {
    vi.useRealTimers();
  }
});

it("returns to the library list when the type filter excludes the open capability", async () => {
  vi.mocked(api.fetchCapabilityOverview).mockImplementation(
    async ({ kind, sourceId } = {}) =>
      ({
        ok: true,
        result: {
          items: !sourceId && kind !== "mcp" ? [legacy] : [],
          total_count: !sourceId && kind !== "mcp" ? 1 : 0,
          has_more: false,
        },
      }) as never,
  );
  await openLibraryRow();
  const group = host.querySelector('[aria-label="capabilityCenter.typeFilter"]');
  const mcp = [...(group?.querySelectorAll("button") || [])].find((button) =>
    button.textContent?.includes("capabilityCenter.typeOptions.mcp"),
  );
  await act(async () => mcp?.click());
  expect(api.fetchCapabilityOverview).toHaveBeenLastCalledWith(
    expect.objectContaining({ kind: "mcp" }),
  );
  expect(host.querySelector("[data-capability-detail-page]")).toBeNull();
});

it("keeps the detail open while enabling refreshes through a temporarily empty list", async () => {
  let emptyNextList = false;
  vi.mocked(api.fetchGroupCapabilityState).mockResolvedValue({
    ok: true,
    result: { enabled_capabilities: [] },
  } as never);
  vi.mocked(api.fetchCapabilityOverview).mockImplementation(async ({ sourceId } = {}) => {
    const empty = Boolean(!sourceId && emptyNextList);
    if (empty) emptyNextList = false;
    return {
      ok: true,
      result: {
        items: sourceId || empty ? [] : [legacy],
        total_count: sourceId || empty ? 0 : 1,
        has_more: false,
      },
    } as never;
  });
  vi.mocked(api.enableGroupCapability).mockResolvedValue({ ok: true, result: {} } as never);
  await openLibraryRow();
  emptyNextList = true;
  const detail = host.querySelector("[data-capability-detail-page]")!;
  const enable = [...detail.querySelectorAll<HTMLButtonElement>("button")].find((button) =>
    button.textContent?.includes("capabilityCenter.controls.enableForGroup"),
  )!;
  await act(async () => enable.click());
  expect(api.enableGroupCapability).toHaveBeenCalledOnce();
  expect(host.querySelector("[data-capability-detail-page]")).not.toBeNull();
  expect(host.textContent).toContain("Old search result");
});
