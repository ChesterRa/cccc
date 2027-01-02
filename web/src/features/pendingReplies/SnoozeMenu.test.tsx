// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { SnoozeMenu } from "./SnoozeMenu";
import type { SnoozeTarget } from "../../services/api/pendingReplies";
import { useUIStore } from "../../stores/useUIStore";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }),
}));
const mocks = vi.hoisted(() => ({ snooze: vi.fn() }));
vi.mock("../../services/api/pendingReplies", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/pendingReplies")>()),
  setSnooze: mocks.snooze,
}));

it("sends the time and version it was opened on, so a change from elsewhere is refused", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  mocks.snooze.mockReset().mockResolvedValue({ ok: false, error: { code: "snooze_conflict" } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const changed = vi.fn();
  const render = (until: string, rev: number, disabled = false) => {
    const target: SnoozeTarget = { kind: "task", id: "T1", rev };
    return act(async () =>
      root.render(
        <SnoozeMenu
          groupId="g"
          target={target}
          until={until}
          disabled={disabled}
          onChanged={changed}
        />,
      ),
    );
  };
  try {
    await render("2027-01-02T08:00:00Z", 4);
    await act(async () => host.querySelector<HTMLButtonElement>("[data-snooze-trigger]")!.click());
    // Another device moves it and edits the task while the menu is open here.
    await render("2027-01-03T08:00:00Z", 5);
    await act(async () =>
      document.querySelector<HTMLButtonElement>('[data-snooze-duration="86400"]')!.click(),
    );
    expect(mocks.snooze).toHaveBeenCalledWith(
      "g",
      { kind: "task", id: "T1", rev: 4 },
      86400,
      "2027-01-02T08:00:00Z",
    );
    expect(changed).toHaveBeenCalledTimes(1);

    // A send that starts while the menu is open shuts it; nothing is written.
    mocks.snooze.mockClear();
    await act(async () => host.querySelector<HTMLButtonElement>("[data-snooze-trigger]")!.click());
    expect(document.querySelector("[data-snooze-menu]")).not.toBeNull();
    await render("2027-01-03T08:00:00Z", 5, true);
    expect(document.querySelector("[data-snooze-menu]")).toBeNull();
    expect(mocks.snooze).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("says nothing of a snooze an answer overtook; the list read again shows what happened", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  useUIStore.setState({ notice: null });
  let release!: (value: unknown) => void;
  mocks.snooze
    .mockReset()
    .mockImplementationOnce(() => new Promise((resolve) => (release = resolve)));
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const changed = vi.fn();
  const render = (disabled: boolean) =>
    act(async () =>
      root.render(
        <SnoozeMenu
          groupId="g"
          target={{ kind: "request", id: "r1" }}
          until={null}
          disabled={disabled}
          onChanged={changed}
        />,
      ),
    );
  try {
    await render(false);
    await act(async () => host.querySelector<HTMLButtonElement>("[data-snooze-trigger]")!.click());
    await act(async () =>
      document.querySelector<HTMLButtonElement>('[data-snooze-duration="86400"]')!.click(),
    );
    // The answer is sent while the snooze is still on its way; the snooze then succeeds.
    await render(true);
    await act(async () =>
      release({
        ok: true,
        result: { group_id: "g", kind: "request", id: "r1", until: "2027-01-03T08:00:00Z" },
      }),
    );
    expect(changed).toHaveBeenCalledTimes(1);
    expect(useUIStore.getState().notice).toBeNull();

    // Without an answer meanwhile, the same success is said.
    await render(false);
    mocks.snooze.mockResolvedValueOnce({
      ok: true,
      result: { group_id: "g", kind: "request", id: "r1", until: "2027-01-03T08:00:00Z" },
    });
    await act(async () => host.querySelector<HTMLButtonElement>("[data-snooze-trigger]")!.click());
    await act(async () =>
      document.querySelector<HTMLButtonElement>('[data-snooze-duration="86400"]')!.click(),
    );
    expect(useUIStore.getState().notice?.message).toBe("snoozeDone");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
