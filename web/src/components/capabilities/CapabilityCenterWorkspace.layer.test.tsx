// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { useModalA11y } from "../../hooks/useModalA11y";

// One t for every render, as i18next gives: effects that depend on it must not rerun each time.
const i18n = vi.hoisted(() => ({ t: (key: string) => key, i18n: { language: "en" } }));
vi.mock("react-i18next", () => ({ useTranslation: () => i18n }));
const data = vi.hoisted(() => ({
  domains: [],
  error: "",
  hasMore: false,
  items: [],
  matchedQuery: null,
  loading: false,
  loadState: async () => null,
  refresh: async () => {},
  selectedId: "",
  setError: () => {},
  setSelectedId: () => {},
  sources: {},
  state: null,
  summaryStats: null,
  totalCount: 0,
}));
const enableGroupCapability = vi.hoisted(() => vi.fn());
vi.mock("./useCapabilityCenterData", () => ({ useCapabilityCenterData: () => data }));
vi.mock("../../services/api", () => ({
  fetchGroup: async () => ({ ok: true, result: { group: { title: "Fixture Group" } } }),
  enableGroupCapability,
}));
import { CapabilityCenterWorkspace } from "./CapabilityCenterWorkspace";

afterEach(() => {
  vi.unstubAllGlobals();
  document.body.innerHTML = "";
});

// Stands in for the settings or context panel the center opens from.
function Panel({ onClose, children }: { onClose: () => void; children?: ReactNode }) {
  const { modalRef } = useModalA11y(true, onClose);
  return (
    <div ref={modalRef}>
      <button id="open-center">Open capability center</button>
      {children}
    </div>
  );
}

it("closes on Escape before the panel below it and gives focus back to the button that opened it", async () => {
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    callback(0);
    return 1;
  });
  vi.stubGlobal("cancelAnimationFrame", vi.fn());
  const closePanel = vi.fn();
  const closeCenter = vi.fn();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const show = (centerOpen: boolean) =>
    act(async () =>
      root.render(
        <>
          <Panel onClose={closePanel} />
          {centerOpen ? (
            <CapabilityCenterWorkspace isOpen onClose={closeCenter} groupId="g1" />
          ) : null}
        </>,
      ),
    );
  await show(false);
  const opener = host.querySelector<HTMLButtonElement>("#open-center")!;
  opener.focus();
  await show(true);
  const center = document.querySelector<HTMLElement>("[data-capability-center]")!;
  expect(center.getAttribute("role")).toBe("dialog");
  expect(center.getAttribute("aria-modal")).toBe("true");
  expect(center.contains(document.activeElement)).toBe(true);

  await act(async () => {
    document.activeElement!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }),
    );
  });
  expect(closeCenter).toHaveBeenCalledTimes(1);
  expect(closePanel).not.toHaveBeenCalled();

  await show(false);
  expect(document.activeElement).toBe(opener);
  await act(async () => root.unmount());
});

it("shows the daemon's enabled count for the whole query, not the loaded page's", async () => {
  const saved = { ...data };
  // The page holds one entry that is not enabled; the enabled ones are on other pages.
  Object.assign(data, {
    items: [{ capability_id: "skill:fixture:page", kind: "skill", name: "page" }],
    state: { enabled_capabilities: ["skill:fixture:elsewhere", "skill:fixture:other"] },
    summaryStats: {
      total: 3,
      skills: 3,
      mcp: 0,
      packs: 0,
      enabled: 2,
      slashHidden: 0,
      blocked: 0,
      needsSetup: 0,
      sources: 0,
    },
    totalCount: 3,
  });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () =>
      root.render(<CapabilityCenterWorkspace isOpen onClose={vi.fn()} groupId="g1" />),
    );
    const library = Array.from(document.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("capabilityCenter.sections.library.label"),
    )!;
    await act(async () => library.click());
    const label = Array.from(document.querySelectorAll("div")).find(
      (node) => node.textContent === "capabilityCenter.stats.enabled",
    )!;
    expect(label.nextElementSibling?.textContent).toBe("2");
  } finally {
    await act(async () => root.unmount());
    Object.assign(data, saved);
  }
});

it("refreshes the current state after an enable conflict and keeps the conflict visible", async () => {
  const saved = { ...data };
  const id = "skill:fixture:changed";
  const refresh = vi.fn(async () => {
    // Refresh clears prior errors while replacing the displayed state.
    Object.assign(data, { error: "", state: { enabled_capabilities: [id] } });
  });
  Object.assign(data, {
    items: [{ capability_id: id, kind: "skill", name: "Changed skill" }],
    totalCount: 1,
    state: { enabled_capabilities: [] },
    refresh,
    setError: (message: string) => {
      data.error = message;
    },
  });
  enableGroupCapability.mockResolvedValue({
    ok: false,
    error: { code: "capability_conflict", message: "preparation superseded" },
  });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<CapabilityCenterWorkspace isOpen groupId="g1" />));
    const library = Array.from(document.querySelectorAll("button")).find((button) =>
      button.textContent?.includes("capabilityCenter.sections.library.label"),
    )!;
    await act(async () => library.click());
    const enable = document.querySelector<HTMLButtonElement>(
      'button[aria-label="capabilityCenter.enable.enable"]',
    )!;
    expect(enable).not.toBeNull();
    await act(async () => enable.click());
    expect(enableGroupCapability).toHaveBeenCalledOnce();
    expect(refresh).toHaveBeenCalledOnce();
    // The data hook is a static fixture here; show the snapshot its refresh just replaced.
    await act(async () => root.render(<CapabilityCenterWorkspace isOpen groupId="g1" />));
    expect(document.body.textContent).toContain("capabilityCenter.enable.conflict");
    expect(
      document.querySelector('button[aria-label="capabilityCenter.enable.disable"]'),
    ).not.toBeNull();
  } finally {
    await act(async () => root.unmount());
    Object.assign(data, saved);
    enableGroupCapability.mockReset();
    host.remove();
  }
});
