// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { VoiceTarget, VoiceTargetRoster } from "../../services/api/codexVoice";
import { CHET_TARGET, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import { VoiceTargetPicker } from "./VoiceTargetPicker";
import { voiceTargetKey } from "./voiceTargetText";

const mocks = vi.hoisted(() => ({ fetchVoiceTargets: vi.fn(), groupOrder: [] as string[] }));

vi.mock("../../services/api/codexVoice", () => ({ fetchVoiceTargets: mocks.fetchVoiceTargets }));
vi.mock("../../stores/useGroupStore", () => ({
  useGroupStore: (select: (state: { groupOrder: string[] }) => unknown) =>
    select({ groupOrder: mocks.groupOrder }),
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  mocks.fetchVoiceTargets.mockReset();
  mocks.groupOrder = [];
  localStorage.clear();
  useVoiceTargetStore.setState({
    idle: CHET_TARGET,
    roster: null,
    rosterFailed: false,
    idleReset: null,
  });
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const roster: VoiceTargetRoster = {
  groups: [
    {
      group_id: "g_sample",
      group_title: "样例组",
      members: [
        { actor_id: "dev", name: "开发", runtime: "claude" },
        { actor_id: "review", name: "审查", runtime: "codex" },
      ],
    },
    {
      group_id: "g_release",
      group_title: "发布组",
      members: [{ actor_id: "dev", name: "开发", runtime: "claude" }],
    },
  ],
};

async function open(value: VoiceTarget = { kind: "chet" }, onChange = vi.fn()) {
  await act(async () =>
    root.render(<VoiceTargetPicker value={value} onChange={onChange} isDark={false} />),
  );
  const trigger = host.querySelector<HTMLButtonElement>('button[role="combobox"]')!;
  await act(async () => trigger.click());
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  return onChange;
}

async function reopen() {
  const trigger = host.querySelector<HTMLButtonElement>('button[role="combobox"]')!;
  await act(async () => trigger.click());
  await act(async () => trigger.click());
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
}

const items = () => [...document.querySelectorAll<HTMLElement>('[cmdk-item=""]')];
const labels = () => items().map((item) => item.textContent);
const headings = () =>
  [...document.querySelectorAll<HTMLElement>('[cmdk-group-heading=""]')].map((h) => h.textContent);
const notice = () => document.querySelector("[data-voice-roster-stale]")?.textContent ?? null;

it("reads the roster on open and lists Chet first, then Groups in the sidebar's order", async () => {
  mocks.fetchVoiceTargets.mockResolvedValue({ ok: true, result: roster });
  mocks.groupOrder = ["g_release", "g_sample"];
  await open();
  expect(mocks.fetchVoiceTargets).toHaveBeenCalledOnce();
  expect(headings()).toEqual(["发布组", "样例组"]);
  expect(labels()).toEqual([
    "Chetmodals:chet.subtitle",
    "开发Claude Code",
    "开发Claude Code",
    "审查Codex CLI",
  ]);
  expect(notice()).toBeNull();
});

it("keeps two Groups with the same title in separate sections", async () => {
  mocks.fetchVoiceTargets.mockResolvedValue({
    ok: true,
    result: {
      groups: [
        {
          group_id: "g_a",
          group_title: "开发组",
          members: [{ actor_id: "a", name: "甲", runtime: "codex" }],
        },
        {
          group_id: "g_b",
          group_title: "开发组",
          members: [{ actor_id: "b", name: "乙", runtime: "codex" }],
        },
      ],
    },
  });
  await open();
  expect(headings()).toEqual(["开发组", "开发组"]);
});

it("reports the chosen member with the names the row shows, told apart from a namesake by Group", async () => {
  mocks.fetchVoiceTargets.mockResolvedValue({ ok: true, result: roster });
  mocks.groupOrder = ["g_sample", "g_release"];
  const onChange = await open();
  await act(async () => items()[3].click());
  expect(onChange).toHaveBeenCalledExactlyOnceWith({
    kind: "member",
    group_id: "g_release",
    actor_id: "dev",
    name: "开发",
    group_title: "发布组",
    runtime: "claude",
  });
});

it("offers only Chet, and says so, when the roster has never been read", async () => {
  mocks.fetchVoiceTargets.mockResolvedValue({ ok: false, error: { code: "permission_denied" } });
  await open();
  expect(labels()).toEqual(["Chetmodals:chet.subtitle"]);
  expect(notice()).toBe("chat:voiceTarget.unavailable");
});

it("keeps the last roster it read when a later read fails, and says the list may be old", async () => {
  mocks.fetchVoiceTargets.mockResolvedValueOnce({ ok: true, result: roster });
  await open();
  expect(labels()).toHaveLength(4);
  mocks.fetchVoiceTargets.mockResolvedValueOnce({ ok: false, error: { code: "unavailable" } });
  await reopen();
  expect(mocks.fetchVoiceTargets).toHaveBeenCalledTimes(2);
  expect(labels()).toHaveLength(4);
  expect(notice()).toBe("chat:voiceTarget.stale");
});

it("keys targets by Group and member, so the same name in two Groups stays distinct", () => {
  expect(voiceTargetKey({ kind: "chet" })).toBe("chet");
  expect(voiceTargetKey({ kind: "member", group_id: "g_a", actor_id: "dev" })).not.toBe(
    voiceTargetKey({ kind: "member", group_id: "g_b", actor_id: "dev" }),
  );
});
