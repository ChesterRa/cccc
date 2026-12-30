// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { ActorProfilesTab } from "./ActorProfilesTab";
import type { ActorProfile } from "../../../types";

const fixture = vi.hoisted(() => ({
  keys: vi.fn(),
  save: vi.fn(),
  env: vi.fn(),
  profiles: vi.fn(),
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../../services/api", () => ({
  fetchProfilePrivateEnvKeys: fixture.keys,
  saveProfile: fixture.save,
  updateProfilePrivateEnv: fixture.env,
  fetchWebAccessSession: vi.fn(async () => ({ ok: true, result: {} })),
  listProfiles: fixture.profiles,
}));
vi.mock("../../CapabilityPicker", () => ({ CapabilityPicker: () => null }));
vi.mock("../../SelectCombobox", () => ({ SelectCombobox: () => null }));
vi.mock("../RuntimeSelector", () => ({
  RuntimeSelector: ({
    value,
    allowedRuntimes,
    runtimeMode,
    onChange,
  }: {
    value: string;
    allowedRuntimes?: readonly string[];
    runtimeMode: string;
    onChange(value: string): void;
  }) => (
    <select
      aria-label="profile-runtime"
      value={value}
      data-runtime-mode={runtimeMode}
      onChange={(event) => onChange(event.target.value)}
    >
      {(allowedRuntimes || ["codex", "kimi", "auggie", "pi", "chatgpt_dots"]).map((runtime) => (
        <option key={runtime} value={runtime}>
          {runtime}
        </option>
      ))}
    </select>
  ),
}));
vi.mock("../AcpRuntimeMode", () => ({ AcpRuntimeMode: () => null }));
function profile(id: string): ActorProfile {
  return {
    id,
    revision: 1,
    name: id,
    runtime: "codex",
    command: "",
    submit: "enter",
  } as ActorProfile;
}
function deferred() {
  let resolve!: (value: unknown) => void;
  const promise = new Promise((done) => {
    resolve = done;
  });
  return { promise, resolve };
}
const metadata = (key: string) => ({
  ok: true,
  result: { keys: [key], masked_values: { [key]: "synthetic-mask" } },
});
let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  fixture.keys.mockReset().mockResolvedValue(metadata("CURRENT_KEY"));
  fixture.save.mockReset().mockResolvedValue({ ok: true, result: { profile: profile("B") } });
  fixture.env.mockReset().mockResolvedValue({ ok: true, result: {} });
  fixture.profiles.mockReset().mockResolvedValue({ ok: true, result: { profiles: [] } });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});
const render = (id: string | null, nonce: number) =>
  act(async () =>
    root.render(
      <ActorProfilesTab
        isDark={false}
        isActive
        scope="global"
        editorOnly
        editorRequest={{ nonce, ...(id ? { profile: profile(id) } : {}) }}
      />,
    ),
  );
const dialog = () => document.querySelector('[role="dialog"]')!;
it("edits and saves a Dots Profile without loading, copying or writing private credentials", async () => {
  const dotsProfile = { ...profile("dots-profile"), runtime: "chatgpt_dots", command: "" };
  await act(async () =>
    root.render(
      <ActorProfilesTab
        isDark={false}
        isActive
        scope="global"
        editorOnly
        editorRequest={{ nonce: 1, profile: dotsProfile }}
      />,
    ),
  );
  expect(fixture.keys).not.toHaveBeenCalled();
  expect(dialog().textContent).not.toContain("actorProfiles.secrets");
  await act(async () =>
    [...dialog().querySelectorAll("button")]
      .find((button) => button.textContent === "common:save")!
      .click(),
  );
  expect(fixture.save).toHaveBeenCalledWith(
    expect.objectContaining({ runtime: "chatgpt_dots", command: "", env: {} }),
    1,
  );
  expect(fixture.env).not.toHaveBeenCalled();
  expect(JSON.stringify(fixture.save.mock.calls)).not.toContain("actor_token");
});
it("distinguishes native, ACP and RPC Profiles in the management list", async () => {
  fixture.profiles.mockResolvedValue({
    ok: true,
    result: {
      profiles: [
        { ...profile("native"), runtime: "kimi", runtime_mode: "default", name: "Shared name" },
        { ...profile("controlled"), runtime: "kimi", runtime_mode: "acp", name: "Shared name" },
        { ...profile("rpc"), runtime: "pi", runtime_mode: "default", name: "Shared name" },
      ],
    },
  });
  await act(async () => root.render(<ActorProfilesTab isDark={false} isActive scope="global" />));
  expect(host.textContent).toContain("Kimi Code · TUI");
  expect(host.textContent).toContain("Kimi Code · ACP");
  expect(host.textContent).toContain("Pi · RPC");
});
it("shows how to create a first Profile and leaves search available for a nonempty library", async () => {
  await act(async () => root.render(<ActorProfilesTab isDark={false} isActive scope="global" />));
  const search = () => host.querySelector('input[placeholder="actorProfiles.searchPlaceholder"]');
  const button = (label: string) =>
    [...host.querySelectorAll("button")].find((item) => item.textContent === label);
  expect(host.textContent).toContain("actorProfiles.empty");
  expect(button("actorProfiles.newProfile")).toBeDefined();
  expect(search()).toBeNull();

  fixture.profiles.mockResolvedValue({ ok: true, result: { profiles: [profile("existing")] } });
  await act(async () => button("actorProfiles.refresh")?.click());
  expect(host.textContent).not.toContain("actorProfiles.empty");
  expect(search()).not.toBeNull();
});
it.each([
  ["pi", undefined, "default"],
  ["kimi", "acp", "acp"],
  ["auggie", "acp", "acp"],
  ["kiro", "acp", "acp"],
  ["hermes", "acp", "acp"],
  ["droid", "acp", "acp"],
] as const)(
  "saves %s from the shared Voice Profile editor with its controlled surface",
  async (runtime, savedMode, shownMode) => {
    await act(async () =>
      root.render(
        <ActorProfilesTab
          isDark={false}
          isActive
          scope="global"
          editorOnly
          structuredOnly
          editorRequest={{ nonce: 1, profile: profile("A") }}
        />,
      ),
    );
    const selector = dialog().querySelector<HTMLSelectElement>(
      'select[aria-label="profile-runtime"]',
    )!;
    expect([...selector.options].map((option) => option.value)).toContain(runtime);
    await act(async () => {
      selector.value = runtime;
      selector.dispatchEvent(new Event("change", { bubbles: true }));
    });
    expect(selector.dataset.runtimeMode).toBe(shownMode);
    await act(async () =>
      [...dialog().querySelectorAll("button")]
        .find((button) => button.textContent === "common:save")!
        .click(),
    );
    expect(fixture.save.mock.calls[0][0].runtime).toBe(runtime);
    expect(fixture.save.mock.calls[0][0].runtime_mode).toBe(savedMode);
    expect(fixture.save.mock.calls[0][0].id).toBe("A");
  },
);
const input = (value: string) =>
  act(async () => {
    const field = dialog().querySelector(
      'textarea[placeholder="actorProfiles.setSecretsPlaceholder"]',
    )!;
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
      field,
      value,
    );
    field.dispatchEvent(new Event("input", { bubbles: true }));
  });

it.each(["response", "rejection", "validation"])(
  "keeps the same editor's pending credential metadata after a save %s failure",
  async (failure) => {
    const keys = deferred();
    fixture.keys.mockReturnValueOnce(keys.promise);
    if (failure === "rejection")
      fixture.save.mockRejectedValueOnce(new Error("Synthetic save failed"));
    else
      fixture.save.mockResolvedValueOnce({
        ok: false,
        error: { code: "fixture_failure", message: "Synthetic save failed" },
      });
    await render("A", 1);
    const draft = failure === "validation" ? "INVALID_WITHOUT_EQUALS" : "DRAFT_SETTING=synthetic";
    await input(draft);
    await act(async () =>
      [...dialog().querySelectorAll("button")]
        .find((element) => element.textContent === "common:save")!
        .click(),
    );
    expect(fixture.save).toHaveBeenCalledTimes(failure === "validation" ? 0 : 1);
    expect(fixture.env).not.toHaveBeenCalled();
    await act(async () => keys.resolve(metadata("STORED_KEY")));
    expect(dialog().textContent).toContain("STORED_KEY");
    expect(dialog().textContent).not.toContain("actorProfiles.noSecrets");
    expect(dialog().querySelector('[title="STORED_KEY=synthetic-mask"]')).not.toBeNull();
    expect(dialog().querySelector("textarea")!.value).toBe(draft);
    expect(
      [...dialog().querySelectorAll<HTMLButtonElement>("button")].find(
        (element) => element.textContent === "common:save",
      )!.disabled,
    ).toBe(false);
  },
);

it.each([true, false])(
  "still rejects the prior editor's metadata after a save and replacement (save ok=%s)",
  async (success) => {
    const oldKeys = deferred();
    fixture.keys.mockReturnValueOnce(oldKeys.promise).mockResolvedValue(metadata("B_KEY"));
    fixture.save.mockResolvedValueOnce(
      success
        ? { ok: true, result: { profile: { ...profile("A"), revision: 2 } } }
        : { ok: false, error: { code: "fixture_failure", message: "Synthetic save failed" } },
    );
    await render("A", 1);
    await act(async () =>
      [...dialog().querySelectorAll("button")]
        .find((element) => element.textContent === "common:save")!
        .click(),
    );
    await render("B", 2);
    await input("B_DRAFT=synthetic");
    await act(async () => oldKeys.resolve(metadata("A_KEY")));
    expect(dialog().textContent).toContain("B_KEY");
    expect(dialog().textContent).not.toContain("A_KEY");
    expect(dialog().querySelector("textarea")!.value).toBe("B_DRAFT=synthetic");
  },
);

it("drops Profile A metadata arriving after Profile B and preserves B's new private-env draft", async () => {
  const a = deferred();
  fixture.keys.mockImplementation((id: string) =>
    id === "A" ? a.promise : Promise.resolve(metadata("B_KEY")),
  );
  await render("A", 1);
  await render("B", 2);
  await input("B_DRAFT=synthetic");
  await act(async () => a.resolve(metadata("A_KEY")));
  expect(dialog().textContent).toContain("B_KEY");
  expect(dialog().textContent).not.toContain("A_KEY");
  expect(dialog().querySelector("textarea")!.value).toBe("B_DRAFT=synthetic");
  await act(async () =>
    [...dialog().querySelectorAll("button")]
      .find((button) => button.textContent === "common:save")!
      .click(),
  );
  expect(fixture.save.mock.calls[0][0].id).toBe("B");
  expect(fixture.env.mock.calls[0][0]).toBe("B");
});

it("clears the old Profile badges immediately while the replacement metadata is still loading", async () => {
  await render("A", 1);
  expect(dialog().textContent).toContain("CURRENT_KEY");
  const b = deferred();
  fixture.keys.mockReturnValue(b.promise);
  await render("B", 2);
  expect(dialog().textContent).not.toContain("CURRENT_KEY");
  await act(async () => b.resolve(metadata("B_KEY")));
  expect(dialog().textContent).toContain("B_KEY");
});

it("does not copy an earlier Profile's error into a newly opened editor", async () => {
  const a = deferred();
  fixture.keys.mockReturnValueOnce(a.promise);
  await render("A", 1);
  await render(null, 2);
  await input("NEW_DRAFT=synthetic");
  await act(async () =>
    a.resolve({ ok: false, error: { code: "fixture", message: "obsolete Profile error" } }),
  );
  expect(dialog().textContent).not.toContain("obsolete Profile error");
  expect(dialog().textContent).not.toContain("CURRENT_KEY");
  expect(dialog().querySelector("textarea")!.value).toBe("NEW_DRAFT=synthetic");
});

it("ignores metadata from a closed editor when it is subsequently reopened as a new Profile", async () => {
  const a = deferred();
  fixture.keys.mockReturnValueOnce(a.promise);
  await render("A", 1);
  await act(async () =>
    [...dialog().querySelectorAll("button")]
      .find((button) => button.textContent === "common:cancel")!
      .click(),
  );
  await act(async () => a.resolve(metadata("A_KEY")));
  await render(null, 2);
  expect(dialog().textContent).not.toContain("A_KEY");
});

it("lets Escape and outside clicks close only an unchanged editor", async () => {
  const escape = () =>
    act(async () => {
      dialog().dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
  const outside = () =>
    act(async () => {
      dialog()
        .querySelector(".glass-overlay")!
        .dispatchEvent(new Event("pointerdown", { bubbles: true }));
    });
  await render("A", 1);
  await outside();
  expect(document.querySelector('[role="dialog"]')).toBeNull();

  await render("A", 2);
  await input("DRAFT_SETTING=synthetic");
  await escape();
  expect(dialog().querySelector("textarea")!.value).toBe("DRAFT_SETTING=synthetic");
  await outside();
  expect(document.querySelector('[role="dialog"]')).not.toBeNull();

  // A request that replaces the open editor starts a new unchanged baseline.
  await render("B", 3);
  await escape();
  expect(document.querySelector('[role="dialog"]')).toBeNull();

  await render("C", 4);
  await act(async () => {
    const name = dialog().querySelector<HTMLInputElement>("input")!;
    Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(
      name,
      "Renamed",
    );
    name.dispatchEvent(new Event("input", { bubbles: true }));
  });
  await escape();
  expect(dialog().querySelector("input")!.value).toBe("Renamed");
  await outside();
  expect(document.querySelector('[role="dialog"]')).not.toBeNull();
});

it("closes an unchanged editor from outside at once, before any request answers", async () => {
  const outside = () =>
    act(async () => {
      dialog()
        .querySelector(".glass-overlay")!
        .dispatchEvent(new Event("pointerdown", { bubbles: true }));
    });
  // A blank new editor loads nothing, so no later update recomputes the check.
  await render(null, 1);
  await outside();
  expect(document.querySelector('[role="dialog"]')).toBeNull();

  // A replacement whose secrets are still loading is unchanged as it opens.
  const pending = deferred();
  fixture.keys.mockReturnValue(pending.promise);
  await render("A", 2);
  await render("B", 3);
  await outside();
  expect(document.querySelector('[role="dialog"]')).toBeNull();
  await act(async () => pending.resolve(metadata("LATE_KEY")));
});
