// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useReleaseNotice } from "../../hooks/useReleaseNotice";
import { checkForUpdate, type AutomaticUpdateStatus } from "../../services/api/update";
import { useModalStore } from "../../stores";
import { ReleaseUpdateNotice } from "../app/WebUpdateNotice";
import { MobileSidebarKey } from "./MobileSidebarKey";
import { ReleaseMarker } from "./ReleaseMarker";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: { version?: string }) => key + (values?.version ?? ""),
  }),
}));
const http = vi.hoisted(() => vi.fn());
vi.mock("../../services/api/base", () => ({ apiJson: http }));

const release = { version: "0.4.86", release_notes_url: "https://example.test/notes" };
const automatic = (patch: Partial<AutomaticUpdateStatus>): AutomaticUpdateStatus => ({
  enabled: true,
  disabled_by_environment: false,
  available: release,
  notice: null,
  ...patch,
});
const onOpen = vi.fn();
let host: HTMLDivElement;
let root: Root;

function Page({ admin = true, collapsed = false }: { admin?: boolean; collapsed?: boolean }) {
  const { notice } = useReleaseNotice(admin, "connected", () => {});
  return (
    <>
      {notice ? (
        <div data-notice>
          <ReleaseUpdateNotice notice={notice} onOpenUpdate={() => {}} onDismiss={async () => {}} />
        </div>
      ) : null}
      <MobileSidebarKey onOpenSidebar={() => {}} />
      <ReleaseMarker collapsed={collapsed} onOpen={onOpen} />
    </>
  );
}
const show = (props = {}) => act(async () => root.render(<Page {...props} />));
const find = (selector: string) => host.querySelector<HTMLElement>(selector);
const answer = (status: AutomaticUpdateStatus) =>
  http.mockResolvedValue({ ok: true, result: { status: { automatic: status } } });

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.clearAllMocks();
});

it("stays after the notice was dismissed and opens the check and choice", async () => {
  answer(automatic({}));
  await show();
  expect(find("[data-notice]")).toBeNull();
  expect(find("[data-release-marker]")?.textContent).toBe("releaseMarker0.4.86releaseMarkerAction");
  expect(find("[data-release-dot]")).not.toBeNull();
  expect(find("[data-sidebar-toggle]")?.getAttribute("aria-label")).toContain("0.4.86");
  await act(async () => find("[data-release-marker]")?.click());
  expect(onOpen).toHaveBeenCalledOnce();
  expect(useModalStore.getState().settingsTarget).toMatchObject({
    scope: "global",
    tab: "update",
    checkRelease: true,
  });

  await show({ collapsed: true });
  expect(find("[data-release-marker]")?.textContent).toBe("");
  expect(find("[data-release-marker]")?.getAttribute("aria-label")).toBe("releaseMarker0.4.86");
});

it("appears within a minute on a page that was opened before the first check", async () => {
  vi.useFakeTimers();
  try {
    answer(automatic({ available: null }));
    await show();
    expect(http).toHaveBeenCalled();
    answer(automatic({}));
    await act(async () => void (await vi.advanceTimersByTimeAsync(50_000)));
    expect(find("[data-release-marker]")).toBeNull();
    await act(async () => void (await vi.advanceTimersByTimeAsync(10_000)));
    expect(find("[data-release-marker]")).not.toBeNull();
  } finally {
    vi.useRealTimers();
  }
});

it("leaves a wide page to the notice while it shows, and a phone's covered page to this row", async () => {
  answer(automatic({ notice: release }));
  await show();
  expect(find("[data-notice]")?.textContent).toContain("releaseMarkerAction");
  expect(find("[data-release-marker]")?.classList).toContain("md:hidden");
  expect(find("[data-release-dot]")).not.toBeNull();

  answer(automatic({}));
  await act(async () => void window.dispatchEvent(new Event("focus")));
  expect(find("[data-notice]")).toBeNull();
  expect(find("[data-release-marker]")?.classList).not.toContain("md:hidden");
});

it("goes once a check the user asked for finds nothing newer", async () => {
  answer(automatic({ notice: release }));
  await show();
  expect(find("[data-notice]")).not.toBeNull();
  http.mockResolvedValue({
    ok: true,
    result: { check: { status: "current" }, automatic: automatic({ available: null }) },
  });
  await act(async () => void (await checkForUpdate()));
  expect(find("[data-notice]")).toBeNull();
  expect(find("[data-release-marker]")).toBeNull();
  expect(find("[data-release-dot]")).toBeNull();
});

it("shows nothing to a viewer who may not update the instance", async () => {
  answer(automatic({ notice: release }));
  await show();
  expect(find("[data-release-marker]")).not.toBeNull();
  await show({ admin: false });
  expect(find("[data-release-marker]")).toBeNull();
  expect(find("[data-release-dot]")).toBeNull();
});
