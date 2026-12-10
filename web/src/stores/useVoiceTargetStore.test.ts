// @vitest-environment happy-dom
import { beforeEach, expect, it, vi } from "vite-plus/test";
import type { VoiceTargetRoster, VoiceTargetView } from "../services/api/codexVoice";

const mocks = vi.hoisted(() => ({ fetchVoiceTargets: vi.fn() }));
vi.mock("../services/api/codexVoice", () => ({ fetchVoiceTargets: mocks.fetchVoiceTargets }));

const STORAGE_KEY = "cccc-voice-target";
const member: VoiceTargetView = {
  kind: "member",
  group_id: "g_sample",
  actor_id: "review",
  name: "审查",
  group_title: "样例组",
  runtime: "codex",
};
const roster = (name = "审查"): VoiceTargetRoster => ({
  groups: [
    {
      group_id: "g_sample",
      group_title: "样例组（新名）",
      members: [{ actor_id: "review", name, runtime: "codex" }],
    },
  ],
});

async function freshStore() {
  vi.resetModules();
  return import("./useVoiceTargetStore");
}

beforeEach(() => {
  mocks.fetchVoiceTargets.mockReset();
  localStorage.clear();
});

it("starts with Chet, or with the member this browser chose last", async () => {
  expect((await freshStore()).useVoiceTargetStore.getState().idle).toEqual({
    kind: "chet",
    name: "Chet",
  });
  localStorage.setItem(STORAGE_KEY, JSON.stringify(member));
  expect((await freshStore()).useVoiceTargetStore.getState().idle).toEqual(member);
  localStorage.setItem(STORAGE_KEY, "{not json");
  expect((await freshStore()).useVoiceTargetStore.getState().idle.kind).toBe("chet");
  localStorage.setItem(STORAGE_KEY, JSON.stringify({ kind: "member", group_id: "g_sample" }));
  expect((await freshStore()).useVoiceTargetStore.getState().idle.kind).toBe("chet");
});

it("remembers a chosen member and forgets it when Chet is chosen", async () => {
  const { useVoiceTargetStore, CHET_TARGET } = await freshStore();
  useVoiceTargetStore.getState().choose(member);
  expect(JSON.parse(localStorage.getItem(STORAGE_KEY)!)).toEqual(member);
  useVoiceTargetStore.getState().choose(CHET_TARGET);
  expect(localStorage.getItem(STORAGE_KEY)).toBeNull();
  expect(useVoiceTargetStore.getState().idle).toEqual(CHET_TARGET);
});

it("updates the remembered member's names from a fresh roster", async () => {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(member));
  const { useVoiceTargetStore } = await freshStore();
  mocks.fetchVoiceTargets.mockResolvedValue({ ok: true, result: roster("审查员") });
  await useVoiceTargetStore.getState().refresh();
  const state = useVoiceTargetStore.getState();
  expect(state.idle).toMatchObject({ name: "审查员", group_title: "样例组（新名）" });
  expect(state.idleReset).toBeNull();
  expect(JSON.parse(localStorage.getItem(STORAGE_KEY)!).name).toBe("审查员");
});

it("falls back to Chet only when a roster that was read no longer lists the member", async () => {
  localStorage.setItem(STORAGE_KEY, JSON.stringify(member));
  const { useVoiceTargetStore } = await freshStore();
  mocks.fetchVoiceTargets.mockResolvedValueOnce({ ok: false, error: { code: "unavailable" } });
  await useVoiceTargetStore.getState().refresh();
  expect(useVoiceTargetStore.getState()).toMatchObject({ idle: member, rosterFailed: true });

  mocks.fetchVoiceTargets.mockResolvedValueOnce({ ok: true, result: { groups: [] } });
  await useVoiceTargetStore.getState().refresh();
  const state = useVoiceTargetStore.getState();
  expect(state.idle.kind).toBe("chet");
  expect(state.idleReset).toEqual(member);
  expect(state.rosterFailed).toBe(false);
  expect(localStorage.getItem(STORAGE_KEY)).toBeNull();
});

it("keeps the last good roster when a later read fails", async () => {
  const { useVoiceTargetStore } = await freshStore();
  mocks.fetchVoiceTargets.mockResolvedValueOnce({ ok: true, result: roster() });
  await useVoiceTargetStore.getState().refresh();
  mocks.fetchVoiceTargets.mockResolvedValueOnce({ ok: false, error: { code: "unavailable" } });
  await useVoiceTargetStore.getState().refresh();
  expect(useVoiceTargetStore.getState()).toMatchObject({ roster: roster(), rosterFailed: true });
});

it("ignores an older read that answers after a newer one", async () => {
  const { useVoiceTargetStore } = await freshStore();
  let answerOld: (value: unknown) => void = () => undefined;
  mocks.fetchVoiceTargets
    .mockReturnValueOnce(new Promise((resolve) => (answerOld = resolve)))
    .mockResolvedValueOnce({ ok: true, result: roster("新") });
  const older = useVoiceTargetStore.getState().refresh();
  await useVoiceTargetStore.getState().refresh();
  answerOld({ ok: true, result: roster("旧") });
  await older;
  expect(useVoiceTargetStore.getState().roster).toEqual(roster("新"));
});
