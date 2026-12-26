// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

const state = vi.hoisted(() => ({
  tokenId: "aaaa",
  groups: vi.fn(),
  session: vi.fn(),
  authRequired: null as (() => void) | null,
  translate: (key: string) => key,
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: state.translate }) }));
vi.mock("./auth/AuthTokenLoginForm", () => ({
  AuthTokenLoginForm: ({ onSubmit }: { onSubmit: (token: string) => void }) => (
    <button data-login onClick={() => onSubmit("next-token")}>
      login
    </button>
  ),
}));
vi.mock("../services/api", () => ({
  shouldForceTokenLogin: () => false,
  clearAuthToken: vi.fn(),
  setAuthToken: vi.fn(),
  clearForceTokenLogin: vi.fn(),
  isAuthRequiredErrorCode: (code: string) => code === "unauthorized",
  onAuthRequired: (handler: () => void) => {
    state.authRequired = handler;
    return () => {
      if (state.authRequired === handler) state.authRequired = null;
    };
  },
  fetchWebAccessSession: state.session,
  fetchGroups: state.groups,
}));

import {
  adoptPageCredential,
  resetComposerDraftKeepForTests,
  useComposerDraftKeep,
} from "../hooks/useComposerDraftKeep";
import { composerDraftEntryKey } from "../stores/composerDraftKeep";
import { useComposerStore } from "../stores/useComposerStore";
import { useUIStore } from "../stores/useUIStore";
import { AuthGate } from "./AuthGate";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const frames: string[] = [];
function Workbench() {
  useComposerDraftKeep(true);
  const text = useComposerStore((s) => s.composerText);
  frames.push(text);
  return <p data-composer>{text}</p>;
}

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(async () => {
  sessionStorage.clear();
  resetComposerDraftKeepForTests();
  useComposerStore.setState(useComposerStore.getInitialState(), true);
  useComposerStore.getState().switchGroup(null, "g-a");
  state.tokenId = "aaaa";
  state.groups
    .mockReset()
    .mockResolvedValue({ ok: true, result: { groups: [{ group_id: "g-a" }] } });
  state.session
    .mockReset()
    .mockImplementation(async () => ({
      ok: true,
      result: {
        web_access_session: {
          login_active: true,
          current_browser_signed_in: true,
          is_admin: true,
          principal_kind: "token",
          user_id: "shared-label",
          token_id: state.tokenId,
        },
      },
    }));
  frames.length = 0;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  // Token A has been working in this page and left a kept entry.
  adoptPageCredential("token:aaaa");
  useUIStore.setState({ webIdentityKey: "token:aaaa" });
  useComposerStore.getState().setComposerText("A's unsent words");
  await act(async () =>
    root.render(
      <AuthGate>
        <Workbench />
      </AuthGate>,
    ),
  );
  await act(async () => {
    await Promise.resolve();
  });
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

async function signInAgainAs(tokenId: string) {
  // A mid-session 401 replaces the app with the sign-in form; then the next token signs in.
  expect(state.authRequired).not.toBeNull();
  await act(async () => state.authRequired?.());
  expect(host.querySelector("[data-composer]")).toBeNull();
  state.tokenId = tokenId;
  frames.length = 0;
  await act(async () => (host.querySelector("[data-login]") as HTMLButtonElement).click());
  await act(async () => {
    await Promise.resolve();
  });
}

it("shows another token none of the previous token's unsent words, from the first frame", async () => {
  expect(host.querySelector("[data-composer]")?.textContent).toBe("A's unsent words");
  expect(sessionStorage.getItem(composerDraftEntryKey("g-a"))).not.toBeNull();

  await signInAgainAs("bbbb");

  expect(frames.length).toBeGreaterThan(0);
  expect(frames.every((text) => text === "")).toBe(true);
  expect(useUIStore.getState().webIdentityKey).toBe("token:bbbb");
  expect(sessionStorage.getItem(composerDraftEntryKey("g-a"))).toBeNull();
});

it("keeps the same token's unsent words when it signs in again", async () => {
  await signInAgainAs("aaaa");
  expect(frames[0]).toBe("A's unsent words");
  expect(host.querySelector("[data-composer]")?.textContent).toBe("A's unsent words");
});

it("gives another token nothing of what the previous one could do, before its own check answers", async () => {
  const rights = () => {
    const { canAccessGlobalSettings, isWebAdmin } = useUIStore.getState();
    return [canAccessGlobalSettings, isWebAdmin];
  };
  useUIStore.setState({ canAccessGlobalSettings: true, isWebAdmin: true });
  await signInAgainAs("aaaa");
  expect(rights()).toEqual([true, true]);
  await signInAgainAs("bbbb");
  expect(rights()).toEqual([null, null]);
});
