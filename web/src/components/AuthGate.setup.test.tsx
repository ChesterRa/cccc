// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import * as api from "../services/api";
import { AuthGate } from "./AuthGate";

const translate = (key: string) => key;
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: translate }) }));
vi.mock("../hooks/useTheme", () => ({ useTheme: () => ({ isDark: false }) }));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const request = vi.fn();
const ok = (result: unknown) => Response.json({ ok: true, result });
const denied = (code: string, status = 401) =>
  Response.json({ ok: false, error: { code, message: "private error detail" } }, { status });
const session = (kind = "anonymous", bootstrap = true, active = kind === "token") =>
  ok({
    web_access_session: {
      principal_kind: kind,
      current_browser_signed_in: kind !== "anonymous",
      is_admin: kind === "local" || !bootstrap,
      bootstrap_required: bootstrap,
      login_active: active,
    },
  });

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  api.clearAuthToken();
  api.clearForceTokenLogin();
  vi.stubGlobal("fetch", request.mockReset());
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
});

async function open() {
  await act(async () => root.render(<AuthGate>workbench</AuthGate>));
}

async function submitCode(value: string) {
  const inputs = host.querySelectorAll("input");
  expect(inputs).toHaveLength(2);
  await act(async () => {
    for (const [index, input] of inputs.entries()) {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(
        input,
        index ? value : "owner",
      );
      input.dispatchEvent(new Event("input", { bubbles: true }));
    }
  });
  await act(async () => host.querySelector<HTMLButtonElement>("button[type=submit]")!.click());
}

it("keeps the setup form after a wrong code and checks the cookie before opening Groups", async () => {
  api.setForceTokenLogin();
  request.mockResolvedValueOnce(session());
  await open();
  expect(host.textContent).not.toContain("workbench");
  expect(host.querySelector("input[autocomplete=one-time-code]")).toBeTruthy();
  expect(request).toHaveBeenCalledTimes(1);

  request.mockResolvedValueOnce(denied("bootstrap_required"));
  await submitCode("wrong");
  expect(host.textContent).not.toContain("private error detail");
  expect(host.querySelector("[role=alert]")).toBeTruthy();
  request.mockResolvedValueOnce(ok({ access_token: { token: "test-value", is_admin: true } }));
  await submitCode("retry");
  expect(JSON.parse(request.mock.calls[2][1].body)).toEqual({
    bootstrap_token: "retry",
    user_id: "owner",
    is_admin: true,
    allowed_groups: [],
  });
  expect(host.textContent).toContain("test-value");
  expect(host.textContent).not.toContain("workbench");
  expect(request).toHaveBeenCalledTimes(3);

  // A blocked cookie must not admit the browser or discard the newly created token.
  request.mockResolvedValueOnce(session());
  await act(async () => host.querySelectorAll("button")[1].click());
  expect(host.textContent).toContain("test-value");
  expect(host.textContent).not.toContain("workbench");
  expect(request).toHaveBeenCalledTimes(4);

  request.mockResolvedValueOnce(session("token", false)).mockResolvedValueOnce(ok({ groups: [] }));
  await act(async () => host.querySelectorAll("button")[1].click());
  expect(request.mock.calls.at(-1)?.[0]).toBe("/api/v1/groups");
  expect(request.mock.calls.at(-1)?.[1].headers).not.toHaveProperty("Authorization");
  expect(host.textContent).toBe("workbench");
  expect(api.shouldForceTokenLogin()).toBe(false);

  request.mockResolvedValueOnce(denied("unauthorized"));
  await act(async () => {
    await api.fetchWebAccessSession();
  });
  expect(host.textContent).not.toContain("workbench");
  expect(host.querySelector("[autocomplete=current-password]")).toBeTruthy();
});

it("does not let an anonymous visitor enter before setup", async () => {
  request.mockResolvedValueOnce(session());
  await open();
  expect(host.textContent).not.toContain("workbench");
  request.mockResolvedValueOnce(denied("read_only", 403));
  await submitCode("code");
  expect(host.textContent).toContain("setupReadOnly");
  expect(host.querySelector("input")).toBeNull();
});

it.each(["local", "token"])("preserves existing %s access when setup is pending", async (kind) => {
  request.mockResolvedValueOnce(session(kind));
  await open();
  expect(host.textContent).toBe("workbench");
});

it("keeps explicit sign-out in effect when a local session is available", async () => {
  api.setForceTokenLogin();
  request.mockResolvedValueOnce(session("local"));
  await open();
  expect(host.querySelector("[autocomplete=current-password]")).toBeTruthy();
});

it("still offers sign-in if scoped tokens exist without an administrator", async () => {
  request.mockResolvedValueOnce(session("anonymous", true, true));
  await open();
  const signIn = Array.from(host.querySelectorAll("button")).find(
    (button) => button.textContent === "signIn",
  );
  expect(signIn).toBeTruthy();
  await act(async () => signIn!.click());
  expect(host.querySelector("[autocomplete=current-password]")).toBeTruthy();
});
