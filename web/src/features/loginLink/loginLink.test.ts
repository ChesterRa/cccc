// @vitest-environment happy-dom
import { afterEach, expect, it } from "vite-plus/test";
import { takeLoginLink } from "./loginLink";

const CODE = `wlg_${"0f".repeat(16)}`;

afterEach(() => window.history.replaceState(null, "", "/ui/"));

it("takes a well-formed code and leaves only the path and query", () => {
  window.history.replaceState(null, "", `/ui/?view=phone#login=${CODE}`);
  expect(takeLoginLink()).toEqual({ code: CODE });
  expect(window.location.hash).toBe("");
  expect(`${window.location.pathname}${window.location.search}`).toBe("/ui/?view=phone");
});

it("removes a malformed code too, and offers no code to redeem", () => {
  for (const fragment of ["#login=", "#login=wlg_short", `#login=${CODE.toUpperCase()}`]) {
    window.history.replaceState(null, "", `/ui/${fragment}`);
    expect(takeLoginLink()).toEqual({ code: null });
    expect(window.location.hash).toBe("");
  }
});

it("leaves other fragments alone", () => {
  window.history.replaceState(null, "", "/ui/#message-42");
  expect(takeLoginLink()).toBeNull();
  expect(window.location.hash).toBe("#message-42");
});
