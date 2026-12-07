// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it } from "vite-plus/test";

import { composerDraftEntryKey } from "../stores/composerDraftKeep";
import { useComposerStore } from "../stores/useComposerStore";
import { useUIStore } from "../stores/useUIStore";
import { resetComposerDraftKeepForTests, useComposerDraftKeep } from "./useComposerDraftKeep";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const originalFetch = globalThis.fetch;

afterEach(() => {
  globalThis.fetch = originalFetch;
});

function Probe() {
  useComposerDraftKeep(true);
  return null;
}

it("reads the Group list again for a new credential within the one-second shared read", async () => {
  sessionStorage.clear();
  resetComposerDraftKeepForTests();
  useComposerStore.getState().switchGroup(null, "g-a");
  const listsByCall = [["g-a"], ["g-a", "g-y"]];
  const groupReads: number[] = [];
  globalThis.fetch = async (input) => {
    const path = new URL(String(input), "http://localhost").pathname;
    if (path !== "/api/v1/groups") throw new TypeError(`Unmocked fetch: ${path}`);
    const groups = listsByCall[Math.min(groupReads.length, listsByCall.length - 1)] ?? [];
    groupReads.push(Date.now());
    return new Response(
      JSON.stringify({ ok: true, result: { groups: groups.map((group_id) => ({ group_id })) } }),
      { status: 200, headers: { "content-type": "application/json" } },
    );
  };

  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  useUIStore.setState({ webIdentityKey: "token:xxxx" });
  await act(async () => root.render(<Probe />));
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });
  // Y's own draft for a Group only Y can see, as if Y had used this tab before.
  sessionStorage.setItem(
    composerDraftEntryKey("g-y"),
    JSON.stringify({
      v: 1,
      key: "token:yyyy",
      text: "Y's draft",
      toText: "",
      messageMode: "send",
      agentMentions: [],
      groupMentions: [],
    }),
  );
  useUIStore.setState({ webIdentityKey: "token:yyyy" });
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

  expect(groupReads).toHaveLength(2);
  expect(groupReads[1]! - groupReads[0]!).toBeLessThan(1000);
  // Restoring Y's draft needs Y's own list; X's cached list did not contain g-y.
  expect(useComposerStore.getState().drafts["g-y"]?.composerText).toBe("Y's draft");
  await act(async () => root.unmount());
  host.remove();
});
