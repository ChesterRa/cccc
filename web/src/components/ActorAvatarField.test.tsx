// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { ActorAvatarField } from "./ActorAvatarField";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

it("rejects an unsupported SVG instead of uploading a file that cannot be displayed", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onSelectFile = vi.fn();
  try {
    await act(async () =>
      root.render(
        <ActorAvatarField isDark={false} onSelectFile={onSelectFile} onReset={vi.fn()} />,
      ),
    );
    const input = host.querySelector<HTMLInputElement>('input[type="file"]')!;
    expect(input.accept).not.toContain("svg");
    const choose = async (file: File) => {
      Object.defineProperty(input, "files", { configurable: true, value: [file] });
      await act(async () => input.dispatchEvent(new Event("change", { bubbles: true })));
    };
    await choose(new File(["<svg/>"], "avatar.svg", { type: "image/svg+xml" }));
    expect(onSelectFile).toHaveBeenCalledWith(null);
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("avatarUnsupportedFormat");
    const png = new File(["png"], "avatar.png", { type: "image/png" });
    await choose(png);
    expect(onSelectFile).toHaveBeenCalledWith(png);
    expect(host.querySelector('[role="alert"]')).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("supports switching Default / Initials / Image, validates 1-2 scalars, and applies badge", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onApplyBadge = vi.fn();
  const onReset = vi.fn();
  try {
    await act(async () =>
      root.render(
        <ActorAvatarField
          mode="edit"
          actorId="iron-1"
          title="Fe"
          runtime="claude"
          isDark={false}
          resetDisabled={false}
          onSelectFile={vi.fn()}
          onApplyBadge={onApplyBadge}
          onReset={onReset}
        />,
      ),
    );
    const initialsBtn = host.querySelector<HTMLButtonElement>('[data-avatar-mode="initials"]')!;
    await act(async () => initialsBtn.click());

    const input = host.querySelector<HTMLInputElement>("[data-avatar-initials-input]")!;
    expect(input.value).toBe("Fe");

    const setInput = async (value: string) => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(input, value);
      await act(async () => input.dispatchEvent(new Event("input", { bubbles: true })));
    };

    // >2 scalars shows validation error and disables Apply.
    await setInput("FeO");
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("avatarInvalidInitials");
    const applyBtn = host.querySelector<HTMLButtonElement>("[data-avatar-apply-badge]")!;
    expect(applyBtn.disabled).toBe(true);

    // Valid 2-char initials + explicit color swatch applies via PUT callback.
    await setInput("Cu");
    const tealSwatch = host.querySelector<HTMLButtonElement>(
      '[data-avatar-swatch][data-avatar-badge-color="teal"]',
    )!;
    await act(async () => tealSwatch.click());
    expect(applyBtn.disabled).toBe(false);
    await act(async () => applyBtn.click());
    expect(onApplyBadge).toHaveBeenCalledWith({ initials: "Cu", color: "teal" });

    // Switching back to Default triggers reset when a custom avatar is present.
    const defaultBtn = host.querySelector<HTMLButtonElement>('[data-avatar-mode="default"]')!;
    await act(async () => defaultBtn.click());
    expect(onReset).toHaveBeenCalledTimes(1);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("emits live draft badge updates in create mode and clears them when returning to default", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onDraftBadgeChange = vi.fn();
  const onReset = vi.fn();
  try {
    await act(async () =>
      root.render(
        <ActorAvatarField
          mode="create"
          actorId="cobalt-1"
          title="Co"
          runtime="codex"
          isDark={false}
          onSelectFile={vi.fn()}
          onDraftBadgeChange={onDraftBadgeChange}
          onReset={onReset}
        />,
      ),
    );
    const initialsBtn = host.querySelector<HTMLButtonElement>('[data-avatar-mode="initials"]')!;
    await act(async () => initialsBtn.click());
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith(
      expect.objectContaining({ text: "Co" }),
      false,
    );

    const rustSwatch = host.querySelector<HTMLButtonElement>(
      '[data-avatar-swatch][data-avatar-badge-color="rust"]',
    )!;
    await act(async () => rustSwatch.click());
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith({ text: "Co", color: "rust" }, false);

    const defaultBtn = host.querySelector<HTMLButtonElement>('[data-avatar-mode="default"]')!;
    await act(async () => defaultBtn.click());
    expect(onReset).toHaveBeenCalledTimes(1);
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith(null, false);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("keeps initials mode and custom draft when clearing input or editing actor ID in create mode", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onDraftBadgeChange = vi.fn();
  const renderField = async (actorId: string) => {
    await act(async () =>
      root.render(
        <ActorAvatarField
          mode="create"
          actorId={actorId}
          title={actorId}
          runtime="codex"
          isDark={false}
          onSelectFile={vi.fn()}
          onDraftBadgeChange={onDraftBadgeChange}
          onReset={vi.fn()}
        />,
      ),
    );
  };
  try {
    await renderField("cobalt-1");
    const initialsBtn = host.querySelector<HTMLButtonElement>('[data-avatar-mode="initials"]')!;
    await act(async () => initialsBtn.click());

    const setInput = async (value: string) => {
      const input = host.querySelector<HTMLInputElement>("[data-avatar-initials-input]")!;
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(input, value);
      await act(async () => input.dispatchEvent(new Event("input", { bubbles: true })));
    };

    // Clearing the field stays in Initials, shows validation error, reports (null, true),
    // and allows typing a replacement right away.
    await setInput("");
    expect(
      host
        .querySelector<HTMLButtonElement>('[data-avatar-mode="initials"]')
        ?.getAttribute("aria-pressed"),
    ).toBe("true");
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("avatarInvalidInitials");
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith(null, true);

    await setInput("Fe");
    const rustSwatch = host.querySelector<HTMLButtonElement>(
      '[data-avatar-swatch][data-avatar-badge-color="rust"]',
    )!;
    await act(async () => rustSwatch.click());
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith({ text: "Fe", color: "rust" }, false);

    // Editing actor ID in Create mode preserves manually edited initials and color.
    await renderField("smith-2");
    expect(
      host
        .querySelector<HTMLButtonElement>('[data-avatar-mode="initials"]')
        ?.getAttribute("aria-pressed"),
    ).toBe("true");
    expect(host.querySelector<HTMLInputElement>("[data-avatar-initials-input]")?.value).toBe("Fe");
    expect(
      host
        .querySelector<HTMLButtonElement>('[data-avatar-swatch][data-avatar-badge-color="rust"]')
        ?.getAttribute("aria-pressed"),
    ).toBe("true");
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith({ text: "Fe", color: "rust" }, false);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("reports unapplied initials in edit mode so the dialog's Save can apply them", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const onDraftBadgeChange = vi.fn();
  try {
    await act(async () =>
      root.render(
        <ActorAvatarField
          mode="edit"
          actorId="iron-1"
          title="Fe"
          avatarBadge={{ text: "Fe", color: "rust" }}
          isDark={false}
          onSelectFile={vi.fn()}
          onApplyBadge={vi.fn()}
          onDraftBadgeChange={onDraftBadgeChange}
          onReset={vi.fn()}
        />,
      ),
    );
    // The saved badge itself is not pending.
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith(null, false);

    const input = host.querySelector<HTMLInputElement>("[data-avatar-initials-input]")!;
    const setInput = async (value: string) => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(input, value);
      await act(async () => input.dispatchEvent(new Event("input", { bubbles: true })));
    };
    await setInput("Cu");
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith({ text: "Cu", color: "rust" }, false);
    await setInput("FeO");
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith(null, true);
    // Typing the saved initials back clears the pending state.
    await setInput("Fe");
    expect(onDraftBadgeChange).toHaveBeenLastCalledWith(null, false);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
