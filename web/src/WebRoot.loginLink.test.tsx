// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

vi.mock("./App", () => ({ default: () => <div data-app /> }));
vi.mock("./components/AuthGate", () => ({
  AuthGate: ({ children }: { children: ReactNode }) => <div data-gate>{children}</div>,
}));
vi.mock("./features/connect/ConnectEmbeddedApp", () => ({
  ConnectEmbeddedApp: () => <div data-connect />,
}));
vi.mock("./features/loginLink/LoginLinkConfirm", () => ({
  LoginLinkConfirm: ({
    link,
    onDismiss,
    onSignedIn,
  }: {
    link: { code: string | null };
    onDismiss: () => void;
    onSignedIn: () => void;
  }) => (
    <div data-confirm={link.code ?? "malformed"}>
      <button data-dismiss onClick={onDismiss} />
      <button data-signed-in onClick={onSignedIn} />
    </div>
  ),
}));

import { WebRoot } from "./WebRoot";

const CODE = `wlg_${"9a".repeat(16)}`;
let host: HTMLDivElement;
let root: Root;
const replace = vi.fn();

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  replace.mockReset();
  vi.spyOn(window.location, "replace").mockImplementation(replace);
  window.history.replaceState(null, "", "/ui/");
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

it("asks before sign-in when a link opened the page, and signs in as before after Cancel", async () => {
  await act(async () => root.render(<WebRoot pathname="/ui/" loginLink={{ code: CODE }} />));
  expect(host.querySelector(`[data-confirm="${CODE}"]`)).not.toBeNull();
  expect(host.querySelector("[data-gate]")).toBeNull();

  await act(async () => host.querySelector<HTMLButtonElement>("[data-dismiss]")!.click());
  expect(host.querySelector("[data-confirm]")).toBeNull();
  expect(host.querySelector("[data-app]")).not.toBeNull();
});

it("covers an open app for a link pasted into this tab, and keeps the app on Cancel", async () => {
  await act(async () => root.render(<WebRoot pathname="/ui/" />));
  expect(host.querySelector("[data-app]")).not.toBeNull();

  await act(async () => {
    window.history.replaceState(null, "", `/ui/#login=${CODE}`);
    window.dispatchEvent(new HashChangeEvent("hashchange"));
  });
  expect(window.location.hash).toBe("");
  expect(host.querySelector(`[data-confirm="${CODE}"]`)).not.toBeNull();
  expect(host.querySelector("[data-app]")).not.toBeNull();

  await act(async () => host.querySelector<HTMLButtonElement>("[data-signed-in]")!.click());
  expect(replace).toHaveBeenCalledWith("/ui/");
  expect(host.querySelector("[data-confirm]")).toBeNull();
  expect(host.querySelector("[data-app]")).not.toBeNull();
});

it("reloads without the code even if it could not be removed from the address", async () => {
  window.history.replaceState(null, "", `/ui/?group=g1#login=${CODE}`);
  await act(async () => root.render(<WebRoot pathname="/ui/" loginLink={{ code: CODE }} />));
  await act(async () => host.querySelector<HTMLButtonElement>("[data-signed-in]")!.click());
  expect(replace).toHaveBeenCalledWith("/ui/?group=g1");
});

it("leaves the Connect frame alone", async () => {
  await act(async () => root.render(<WebRoot pathname="/ui/connect" loginLink={{ code: CODE }} />));
  expect(host.querySelector("[data-confirm]")).toBeNull();
  expect(host.querySelector("[data-connect]")).not.toBeNull();
});
