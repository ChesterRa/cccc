// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

const api = vi.hoisted(() => ({ exchange: vi.fn(), clearToken: vi.fn(), clearForce: vi.fn() }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../components/auth/AuthBrandHeader", () => ({
  AuthBrandHeader: ({ children }: { children?: ReactNode }) => <header>{children}</header>,
}));
vi.mock("../../services/api", () => ({
  exchangeWebLogin: api.exchange,
  clearAuthToken: api.clearToken,
  clearForceTokenLogin: api.clearForce,
}));

import { LoginLinkConfirm } from "./LoginLinkConfirm";

const CODE = `wlg_${"3c".repeat(16)}`;
let host: HTMLDivElement;
let root: Root;
const dismissed = vi.fn();
const signedIn = vi.fn();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  for (const mock of [api.exchange, api.clearToken, api.clearForce, dismissed, signedIn]) {
    mock.mockReset();
  }
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

async function show(code: string | null) {
  await act(async () =>
    root.render(<LoginLinkConfirm link={{ code }} onDismiss={dismissed} onSignedIn={signedIn} />),
  );
}

function button(label: string) {
  const found = [...host.querySelectorAll("button")].find((b) => b.textContent === label);
  if (!found) throw new Error(`no ${label} button in: ${host.textContent}`);
  return found;
}

async function press(label: string) {
  await act(async () => button(label).click());
}

it("redeems nothing until Sign In, then drops the old sign-in and hands over", async () => {
  api.exchange.mockResolvedValue("signed_in");
  await show(CODE);
  expect(host.textContent).toContain("loginLink.body");
  expect(api.exchange).not.toHaveBeenCalled();

  await press("signIn");

  expect(api.exchange).toHaveBeenCalledWith(CODE);
  expect(api.clearToken).toHaveBeenCalledTimes(1);
  expect(api.clearForce).toHaveBeenCalledTimes(1);
  expect(signedIn).toHaveBeenCalledTimes(1);
  expect(dismissed).not.toHaveBeenCalled();
});

it("cancels without redeeming or clearing anything", async () => {
  await show(CODE);
  await press("common:cancel");
  expect(dismissed).toHaveBeenCalledTimes(1);
  expect(api.exchange).not.toHaveBeenCalled();
  expect(api.clearToken).not.toHaveBeenCalled();
});

it("shows a malformed link as expired without a request", async () => {
  await show(null);
  expect(host.querySelector("[role=alert]")?.textContent).toBe("loginLink.expired");
  expect(host.textContent).not.toContain("loginLink.body");
  await press("common:close");
  expect(dismissed).toHaveBeenCalledTimes(1);
  expect(api.exchange).not.toHaveBeenCalled();
});

it.each([
  ["expired", "loginLink.expired"],
  ["origin_mismatch", "loginLink.originMismatch"],
])("ends at %s with only Close, keeping the current sign-in", async (result, text) => {
  api.exchange.mockResolvedValue(result);
  await show(CODE);
  await press("signIn");
  expect(host.querySelector("[role=alert]")?.textContent).toBe(text);
  expect(() => button("signIn")).toThrow();
  expect(document.activeElement).toBe(button("common:close"));
  expect(api.clearToken).not.toHaveBeenCalled();
  expect(signedIn).not.toHaveBeenCalled();
});

it("keeps the code for another try after a failure", async () => {
  api.exchange.mockResolvedValueOnce("failed").mockResolvedValueOnce("signed_in");
  await show(CODE);
  await press("signIn");
  expect(host.querySelector("[role=alert]")?.textContent).toBe("loginLink.failed");
  expect(document.activeElement).toBe(button("signIn"));
  await press("signIn");
  expect(api.exchange).toHaveBeenCalledTimes(2);
  expect(signedIn).toHaveBeenCalledTimes(1);
});

it("lets Escape cancel, but not while the request is out", async () => {
  let finish: (value: string) => void = () => {};
  api.exchange.mockReturnValue(new Promise<string>((resolve) => (finish = resolve)));
  await show(CODE);
  await act(async () => button("signIn").click());
  await act(async () => {
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  });
  expect(dismissed).not.toHaveBeenCalled();

  await act(async () => finish("failed"));
  await act(async () => {
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  });
  expect(dismissed).toHaveBeenCalledTimes(1);
});
