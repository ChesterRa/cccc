// @vitest-environment happy-dom
import { afterEach, expect, it, vi } from "vite-plus/test";
import { ccccAnswers } from "./system";

afterEach(() => vi.unstubAllGlobals());

it.each([
  ["its own result", new Response('{"ok":true,"result":{}}'), true],
  [
    "an error of its own",
    new Response('{"ok":false,"error":{"code":"forbidden","message":""}}', { status: 403 }),
    true,
  ],
  ["a gateway's error page", new Response("<html>", { status: 502 }), false],
  ["an empty gateway error", new Response("", { status: 502 }), false],
  ["a page served in its place", new Response("<html>"), false],
])("takes %s for the right thing", async (_, response, answers) => {
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(response));
  expect(await ccccAnswers(1000)).toBe(answers);
});

it("does not wait for a connection that never answers", async () => {
  vi.stubGlobal(
    "fetch",
    vi.fn(
      (_: string, init: RequestInit) =>
        new Promise((_resolve, reject) =>
          init.signal!.addEventListener("abort", () => reject(new Error("timed out"))),
        ),
    ),
  );
  expect(await ccccAnswers(20)).toBe(false);
});
