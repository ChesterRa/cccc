// @vitest-environment happy-dom
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vite-plus/test";

import { WebAccessReachabilityActions } from "./WebAccessReachabilityActions";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

const callbacks = { onSave: vi.fn(), onApply: vi.fn() };

function renderActions(
  overrides: Partial<Parameters<typeof WebAccessReachabilityActions>[0]> = {},
): { buttons: HTMLButtonElement[]; container: HTMLDivElement } {
  const markup = renderToStaticMarkup(
    <WebAccessReachabilityActions
      action="apply"
      actionHint="ready"
      draftGoal="lan"
      savedGoal="lan"
      hasAdminToken={false}
      saveBusy={false}
      applyBusy={false}
      {...callbacks}
      {...overrides}
    />,
  );
  const container = document.createElement("div");
  container.innerHTML = markup;
  return { buttons: [...container.querySelectorAll("button")], container };
}

describe("WebAccessReachabilityActions", () => {
  it("disables apply for remote access without an admin token", () => {
    const [primary] = renderActions().buttons;

    expect(primary.disabled).toBe(true);
    expect(primary.title).toBe("webAccess.remoteAdminTokenRequiredHint");
  });

  it("uses the draft goal for save", () => {
    const [primary] = renderActions({ action: "save", savedGoal: "local" }).buttons;

    expect(primary.disabled).toBe(true);
  });

  it("keeps remote actions enabled once an admin token exists", () => {
    const [primary] = renderActions({ hasAdminToken: true }).buttons;

    expect(primary.disabled).toBe(false);
  });

  it("does not require a token for local-only apply", () => {
    const [primary] = renderActions({ draftGoal: "local", savedGoal: "local" }).buttons;

    expect(primary.disabled).toBe(false);
  });

  // The phone guide owns the address a phone should open; the configured endpoint may be 0.0.0.0.
  it("offers no endpoint copy next to save and apply", () => {
    const { buttons } = renderActions({ hasAdminToken: true });

    expect(buttons).toHaveLength(1);
  });
});
