// @vitest-environment happy-dom
import { createInstance } from "i18next";
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { I18nextProvider, initReactI18next } from "react-i18next";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vite-plus/test";

import chatZh from "../../i18n/locales/zh/chat.json";
import { fetchContext } from "../../services/api";
import { useGroupStore } from "../../stores/useGroupStore";
import { MessageConstraints } from "./MessageConstraints";
import { useConstraintStore } from "./useConstraintStore";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

interface Kept {
  id: string;
  text: string;
  source?: string;
  said?: string;
  replaces?: { id: string; date?: string };
}
type Op = Record<string, unknown> & { op: string };

/** The daemon's rules for one Group, as the Context Ops standard states them. */
class Daemon {
  list: Kept[] = [];
  rev = 4;
  ids = 0;
  ops: Op[] = [];
  /** Decides how the next write is answered, after it has been made or instead of it. */
  next: "" | "answer lost" | "never arrived" | "empty" | "refused" = "";
  /** What somebody else does right after the next write, before the page reads again. */
  meanwhile: (() => void) | undefined;
  offline = false;
  /** Reads answer 200 with nothing in it, as a proxy can. */
  emptyReads = false;

  keep(text: string, source?: string, said?: string) {
    this.list.push({ id: `c${++this.ids}`, text, source, said });
    this.rev += 1;
  }

  handle(url: string, init?: RequestInit): Response {
    if (this.offline) throw new TypeError("network");
    if (init?.method !== "POST" && this.emptyReads) return new Response("");
    if (init?.method !== "POST") {
      expect(url).toContain("/api/v1/groups/g_shop/context");
      return this.reply({
        ok: true,
        result: {
          coordination: {
            brief: { constraints: this.list.map((item) => item.text) },
            constraints_rev: this.rev,
            constraint_meta: this.list.map((item) => ({
              id: item.id,
              source_at: item.said,
              replaces: item.replaces,
            })),
            constraint_sources: Object.fromEntries(
              this.list.flatMap((item) => (item.source ? [[item.id, item.source]] : [])),
            ),
          },
        },
      });
    }
    const [op] = (JSON.parse(String(init.body)) as { ops: Op[] }).ops;
    this.ops.push(op);
    const how = this.next;
    this.next = "";
    if (how === "never arrived") throw new TypeError("network");
    if (how === "empty") return new Response("");
    if (how === "refused") return this.fail("permission_denied", "Only the user may do this");
    if (op.op === "coordination.constraint.drop") {
      const at = this.list.findIndex((item) => item.id === op.constraint_id);
      if (at < 0) return this.fail("version_conflict", "It is no longer current");
      this.list.splice(at, 1);
      this.rev += 1;
    } else {
      expect(op.op).toBe("coordination.constraint.keep");
      if (op.constraints_rev !== this.rev)
        return this.fail("version_conflict", "The constraints have changed");
      this.keep(String(op.text), op.event_id as string | undefined, "2026-12-28T02:20:43Z");
    }
    const revision = this.rev;
    this.meanwhile?.();
    this.meanwhile = undefined;
    if (how === "answer lost") throw new TypeError("network");
    return this.reply({
      ok: true,
      result: {
        success: true,
        dry_run: false,
        constraints_rev: revision,
        changes: [{ index: 0, op: op.op, detail: "applied" }],
      },
    });
  }

  reply(body: unknown) {
    return new Response(JSON.stringify(body), { headers: { "content-type": "application/json" } });
  }

  fail(code: string, message: string) {
    return this.reply({ ok: false, error: { code, message } });
  }
}

const i18n = createInstance();
let daemon: Daemon;
let host: HTMLDivElement;
let root: Root;

beforeAll(async () => {
  await i18n
    .use(initReactI18next)
    .init({
      lng: "zh",
      defaultNS: "chat",
      resources: { zh: { chat: chatZh } },
      interpolation: { escapeValue: false },
    });
});

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["Date"], now: new Date("2027-01-20T07:00:00Z") });
  daemon = new Daemon();
  vi.stubGlobal(
    "fetch",
    vi.fn(async (url: string, init?: RequestInit) => daemon.handle(String(url), init)),
  );
  // Coming from another Group, as a visit does.
  useGroupStore.setState({ selectedGroupId: "", groupContext: null });
  useGroupStore.setState({ selectedGroupId: "g_shop" });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

/** What a `context.sync` event sets off: the page reads the Group again. */
async function sync() {
  await act(async () => {
    const response = await fetchContext("g_shop", { detail: "overview", fresh: true });
    if (response.ok) useGroupStore.getState().setGroupContext(response.result);
  });
}

async function show(...events: string[]) {
  await sync();
  act(() =>
    root.render(
      <I18nextProvider i18n={i18n}>
        {events.map((id) => (
          <section key={id} data-event={id}>
            <MessageConstraints groupId="g_shop" eventId={id} />
          </section>
        ))}
      </I18nextProvider>,
    ),
  );
}

const under = (id: string) =>
  [...host.querySelectorAll(`[data-event="${id}"] [data-constraint-line]`)].map((line) =>
    [...line.children].map((child) => child.textContent).join(" | "),
  );
const keys = () => [...host.querySelectorAll("button")];
const press = async (label: string) => {
  const key = keys().find((item) => item.textContent === label);
  if (!key) throw new Error(`Missing ${label}: ${host.textContent}`);
  key.focus();
  await act(async () => key.click());
};

it("says under the user's message what was recorded, and takes it back in the same place", async () => {
  daemon.keep("release note 不放中文", "said-today");
  await show("said-today", "other");
  expect(under("said-today")).toEqual(["已记进约束：release note 不放中文 | 不再沿用"]);
  expect(under("other")).toEqual([]);

  await press("不再沿用");
  expect(daemon.ops).toEqual([{ op: "coordination.constraint.drop", constraint_id: "c1" }]);
  expect(daemon.list).toEqual([]);
  expect(under("said-today")).toEqual(["已不再沿用：release note 不放中文 | 撤销"]);
  // The keyboard stays where it was, on the way back.
  expect(document.activeElement?.textContent).toBe("撤销");
  await sync();
  expect(under("said-today")).toEqual(["已不再沿用：release note 不放中文 | 撤销"]);

  await press("撤销");
  expect(daemon.ops[1]).toEqual({
    op: "coordination.constraint.keep",
    text: "release note 不放中文",
    constraints_rev: 6,
    event_id: "said-today",
  });
  expect(under("said-today")).toEqual(["已记进约束：release note 不放中文 | 不再沿用"]);
  expect(document.activeElement?.textContent).toBe("不再沿用");
  // It works again under its new ID.
  await press("不再沿用");
  expect(daemon.ops[2]).toEqual({ op: "coordination.constraint.drop", constraint_id: "c2" });
});

it("names the day of the one it took the place of", async () => {
  daemon.list = [
    {
      id: "c8",
      text: "release note 写英文和日文，不放中文",
      source: "said-later",
      replaces: { id: "c1", date: "2026-12-28T02:20:43Z" },
    },
    { id: "c9", text: "先问再买", source: "said-later", replaces: { id: "c2" } },
  ];
  await show("said-later");
  expect(under("said-later")).toEqual([
    "已记进约束：release note 写英文和日文，不放中文 | （换掉 2026年12月28日那条） | 不再沿用",
    "已记进约束：先问再买 | （换掉之前的一条） | 不再沿用",
  ]);
});

it("takes back one of two from the same message and keeps their order", async () => {
  daemon.keep("甲", "both");
  daemon.keep("别处的", "elsewhere");
  daemon.keep("乙", "both");
  await show("both", "elsewhere");
  await press("不再沿用");
  expect(under("both")).toEqual(["已不再沿用：甲 | 撤销", "已记进约束：乙 | 不再沿用"]);
  expect(under("elsewhere")).toEqual(["已记进约束：别处的 | 不再沿用"]);
  await press("撤销");
  expect(under("both").sort()).toEqual(["已记进约束：乙 | 不再沿用", "已记进约束：甲 | 不再沿用"]);
});

it("does not overrule what was recorded meanwhile until the user presses undo again", async () => {
  daemon.keep("只写英文", "first");
  await show("first", "second");
  await press("不再沿用");
  daemon.keep("写日文", "second");
  // The page already shows the later one: the undo still answers to its own removal.
  await sync();
  await press("撤销");
  expect(daemon.list.map((item) => item.text)).toEqual(["写日文"]);
  expect(under("first")).toEqual([
    "已不再沿用：只写英文 | 撤销 | 约束刚刚又改过。看一眼现在的，还要恢复就再点一次撤销。",
  ]);
  expect(under("second")).toEqual(["已记进约束：写日文 | 不再沿用"]);
  await press("撤销");
  expect(daemon.list.map((item) => item.text)).toEqual(["写日文", "只写英文"]);
  expect(under("first")).toEqual(["已记进约束：只写英文 | 不再沿用"]);
});

const LOOK_FIRST = "约束刚刚又改过。看一眼现在的，还要恢复就再点一次撤销。";

it("goes by what is there when the answer to a write is lost", async () => {
  daemon.keep("只写英文", "first");
  await show("first");
  daemon.next = "answer lost";
  await press("不再沿用");
  expect(under("first")).toEqual(["已不再沿用：只写英文 | 撤销"]);
  // Nothing says who took it out, so the first press only asks to look.
  await press("撤销");
  expect(under("first")).toEqual([`已不再沿用：只写英文 | 撤销 | ${LOOK_FIRST}`]);
  expect(daemon.ops).toHaveLength(1);
  daemon.next = "answer lost";
  await press("撤销");
  expect(under("first")).toEqual(["已记进约束：只写英文 | 不再沿用"]);
  expect(daemon.list).toHaveLength(1);
});

it("does not put it back over a change made while the answer was lost", async () => {
  daemon.keep("只写英文", "first");
  await show("first", "second");
  daemon.next = "answer lost";
  daemon.meanwhile = () => daemon.keep("英日两种", "second");
  await press("不再沿用");
  await press("撤销");
  expect(daemon.list.map((item) => item.text)).toEqual(["英日两种"]);
  expect(under("first")).toEqual([`已不再沿用：只写英文 | 撤销 | ${LOOK_FIRST}`]);
  expect(under("second")).toEqual(["已记进约束：英日两种 | 不再沿用"]);
  await press("撤销");
  expect(daemon.list.map((item) => item.text)).toEqual(["英日两种", "只写英文"]);
});

it("does not take a refusal for success because the same words are still there", async () => {
  daemon.keep("只写英文", "first");
  daemon.keep("只写英文", "first");
  await show("first");
  await press("不再沿用");
  for (const next of ["refused", "never arrived"] as const) {
    daemon.next = next;
    await press("撤销");
    expect(under("first")[0]).toContain("已不再沿用：只写英文 | 撤销 | 没恢复成：");
    expect(daemon.list).toHaveLength(1);
  }
  await press("撤销");
  expect(daemon.list).toHaveLength(2);
  expect(under("first")).toEqual([
    "已记进约束：只写英文 | 不再沿用",
    "已记进约束：只写英文 | 不再沿用",
  ]);
});

it("does not take an empty answer for a change, or for an empty list", async () => {
  daemon.keep("只写英文", "first");
  await show("first");
  daemon.next = "empty";
  await press("不再沿用");
  expect(under("first")[0]).toContain("已记进约束：只写英文 | 不再沿用 | 没撤掉，还在用：");
  expect(daemon.list).toHaveLength(1);
  daemon.next = "empty";
  daemon.emptyReads = true;
  await press("不再沿用");
  expect(under("first")[0]).toContain("已记进约束：只写英文 | 不再沿用 | 没连上，还不知道成没成");
  daemon.emptyReads = false;
  await press("不再沿用");
  daemon.next = "empty";
  await press("撤销");
  expect(under("first")[0]).toContain("已不再沿用：只写英文 | 撤销 | 没恢复成：");
  expect(daemon.list).toHaveLength(0);
});

it("says it does not know when it could read neither the answer nor the list", async () => {
  daemon.keep("只写英文", "first");
  await show("first");
  daemon.offline = true;
  await press("不再沿用");
  expect(under("first")).toEqual([
    "已记进约束：只写英文 | 不再沿用 | 没连上，还不知道成没成。连上以后再看一眼这里。",
  ]);
});

it("says why it is still in force, and can be tried again", async () => {
  daemon.keep("只写英文", "first");
  await show("first");
  daemon.next = "refused";
  await press("不再沿用");
  expect(under("first")).toEqual([
    "已记进约束：只写英文 | 不再沿用 | 没撤掉，还在用：Only the user may do this",
  ]);
  await press("不再沿用");
  expect(under("first")).toEqual(["已不再沿用：只写英文 | 撤销"]);
});

it("offers no undo for one that somebody else had already replaced", async () => {
  daemon.keep("只写英文", "first");
  await show("first");
  daemon.list = [{ id: "c7", text: "写日文", source: "later" }];
  daemon.rev += 1;
  await press("不再沿用");
  expect(under("first")).toEqual([]);
});

it("ignores a second press while the first is under way", async () => {
  daemon.keep("只写英文", "first");
  await show("first");
  const key = keys()[0];
  key.focus();
  await act(async () => {
    key.click();
    await Promise.resolve();
    // It says it is busy without giving up the keyboard, as a disabled key would.
    expect(key.getAttribute("aria-disabled")).toBe("true");
    expect(key.disabled).toBe(false);
    key.click();
  });
  expect(daemon.ops).toHaveLength(1);
  expect(key.hasAttribute("aria-disabled")).toBe(false);
});

it("forgets what was withdrawn once the user leaves the Group", async () => {
  daemon.keep("只写英文", "first");
  await show("first");
  await press("不再沿用");
  expect(useConstraintStore.getState().removed).toHaveLength(1);
  act(() => useGroupStore.setState({ selectedGroupId: "g_other", groupContext: null }));
  expect(under("first")).toEqual([]);
  act(() => useGroupStore.setState({ selectedGroupId: "g_shop" }));
  await sync();
  expect(under("first")).toEqual([]);
});
