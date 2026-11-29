// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { describe, expect, it } from "vite-plus/test";
import { ActorAvatar } from "./ActorAvatar";

describe("ActorAvatar badge rendering and precedence", () => {
  it("follows previewUrl > avatarUrl > avatarBadge > runtime logo precedence", async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
      await act(async () =>
        root.render(
          <ActorAvatar
            runtime="claude"
            avatarBadge={{ text: "Fe", color: "amber" }}
            isDark={false}
            className="lcd-tile"
          />,
        ),
      );
      const badge = host.querySelector("[data-avatar-badge]");
      expect(badge?.textContent).toBe("Fe");
      expect(badge?.getAttribute("data-avatar-badge-color")).toBe("amber");
      expect(host.querySelector("svg")).toBeNull();

      // Uploaded image beats badge, and falling back on image error reveals badge.
      await act(async () =>
        root.render(
          <ActorAvatar
            runtime="claude"
            avatarUrl="/api/v1/groups/g/blobs/abc"
            avatarBadge={{ text: "Fe", color: "amber" }}
            isDark={false}
          />,
        ),
      );
      const img = host.querySelector("img");
      expect(img).not.toBeNull();
      expect(host.querySelector("[data-avatar-badge]")).toBeNull();
      await act(async () => img!.dispatchEvent(new Event("error")));
      expect(host.querySelector("[data-avatar-badge]")?.textContent).toBe("Fe");

      // Unsaved previewUrl beats both saved image and badge.
      await act(async () =>
        root.render(
          <ActorAvatar
            runtime="claude"
            previewUrl="blob:preview"
            avatarUrl="/api/v1/groups/g/blobs/abc"
            avatarBadge={{ text: "Fe", color: "amber" }}
            isDark={false}
          />,
        ),
      );
      expect(host.querySelector("img")?.getAttribute("src")).toBe("blob:preview");
      expect(host.querySelector("[data-avatar-badge]")).toBeNull();
    } finally {
      await act(async () => root.unmount());
      host.remove();
    }
  });

  it("ignores invalid badge colors and falls back to the runtime logo", async () => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
      await act(async () =>
        root.render(
          <ActorAvatar
            runtime="claude"
            avatarBadge={{ text: "Fe", color: "neon" as never }}
            isDark={false}
          />,
        ),
      );
      expect(host.querySelector("[data-avatar-badge]")).toBeNull();
      expect(host.querySelector('svg[viewBox="0 0 16 16"] path')).not.toBeNull();
    } finally {
      await act(async () => root.unmount());
      host.remove();
    }
  });
});
