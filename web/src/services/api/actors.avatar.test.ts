// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { addActor, fetchActors, setActorAvatarBadge } from "./actors";
import { getGroupBlobUrl } from "./groups";
import { setAuthToken } from "./base";

afterEach(() => {
  vi.unstubAllGlobals();
  setAuthToken("");
});

it("projects persisted avatar blobs into actor images and drops them after reset", async () => {
  const actor = { id: "native", avatar_asset_path: "state/blobs/0123456789abcdef" };
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(new Response(JSON.stringify({ ok: true, result: { actors: [actor] } })))
    .mockResolvedValueOnce(
      new Response(
        JSON.stringify({ ok: true, result: { actors: [{ ...actor, avatar_asset_path: "" }] } }),
      ),
    );
  vi.stubGlobal("fetch", fetch);

  const before = await fetchActors("g fixture", false, { noCache: true });
  expect(before.ok).toBe(true);
  if (!before.ok) return;
  const image = before.result.actors[0];
  expect(image.has_custom_avatar).toBe(true);
  expect(image.avatar_url).toBe("/api/v1/groups/g%20fixture/blobs/0123456789abcdef");
  // Chat sender snapshots use the same content-addressed URL and survive a
  // later avatar change or removal.
  expect(getGroupBlobUrl("g fixture", actor.avatar_asset_path)).toBe(image.avatar_url);

  const after = await fetchActors("g fixture", false, { noCache: true });
  expect(after.ok).toBe(true);
  if (!after.ok) return;
  expect(after.result.actors[0].avatar_url).toBeUndefined();
  expect(after.result.actors[0].has_custom_avatar).toBeUndefined();
});

it("projects avatar_badge, sends PUT JSON for badges, and forwards avatar_badge on addActor", async () => {
  const badgeActor = {
    id: "fe",
    avatar_asset_path: "",
    avatar_badge: { text: "Fe", color: "amber" },
  };
  const fetch = vi
    .fn()
    .mockResolvedValueOnce(
      new Response(JSON.stringify({ ok: true, result: { actors: [badgeActor] } })),
    )
    .mockResolvedValueOnce(
      new Response(JSON.stringify({ ok: true, result: { actor: badgeActor } })),
    )
    .mockResolvedValueOnce(
      new Response(JSON.stringify({ ok: true, result: { actor: badgeActor } })),
    );
  vi.stubGlobal("fetch", fetch);

  const listed = await fetchActors("g_1", false, { noCache: true });
  expect(listed.ok).toBe(true);
  if (!listed.ok) return;
  expect(listed.result.actors[0].avatar_badge).toEqual({ text: "Fe", color: "amber" });
  expect(listed.result.actors[0].avatar_url).toBeUndefined();
  expect(listed.result.actors[0].has_custom_avatar).toBe(true);

  await setActorAvatarBadge("g_1", "fe", { initials: "Fe", color: "amber" });
  expect(fetch.mock.calls[1][0]).toBe("/api/v1/groups/g_1/actors/fe/avatar");
  expect(fetch.mock.calls[1][1]?.method).toBe("PUT");
  expect(JSON.parse(String(fetch.mock.calls[1][1]?.body))).toEqual({
    initials: "Fe",
    color: "amber",
  });

  await addActor("g_1", "fe", "peer", "claude", "", undefined, {
    avatarBadge: { text: "Fe", color: "amber" },
  });
  expect(JSON.parse(String(fetch.mock.calls[2][1]?.body)).avatar_badge).toEqual({
    text: "Fe",
    color: "amber",
  });
});
