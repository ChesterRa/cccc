// @vitest-environment happy-dom
import { beforeEach, expect, it } from "vite-plus/test";
import type { GroupMeta } from "../types";
import { useGroupStore } from "./useGroupStore";

const ORDER = "cccc-group-order";
const ARCHIVED = "cccc-archived-group-ids";

const saved = (key: string) => JSON.parse(localStorage.getItem(key) ?? "null");
const store = () => useGroupStore.getState();
const list = (...ids: string[]) =>
  store().setGroups(ids.map((id) => ({ group_id: id, title: id }) as GroupMeta));
/** Another tab saves; the browser tells this one a moment later. */
const save = (key: string, ids: string[]) => localStorage.setItem(key, JSON.stringify(ids));
const notice = (key: string) => window.dispatchEvent(new StorageEvent("storage", { key }));

beforeEach(() => {
  localStorage.clear();
  useGroupStore.setState({ groups: [], groupOrder: [], archivedGroupIds: [] });
});

for (const order of ["notice before list", "list before notice"])
  it(`keeps what another tab archived and ordered: ${order}`, () => {
    list("a", "b", "c");
    save(ARCHIVED, ["b"]);
    save(ORDER, ["c", "a", "b"]);
    const steps = [() => (notice(ARCHIVED), notice(ORDER)), () => list("a", "b", "c")];
    for (const step of order === "list before notice" ? steps.reverse() : steps) step();
    expect([store().archivedGroupIds, store().groupOrder]).toEqual([["b"], ["c", "a", "b"]]);
    expect([saved(ARCHIVED), saved(ORDER)]).toEqual([["b"], ["c", "a", "b"]]);
  });

it("keeps the choice through a list that lacks the Group for a moment", () => {
  list("a", "b", "c");
  store().setGroupOrder(["c", "b", "a"]);
  store().archiveGroup("b");
  list("a", "c");
  list("a", "b", "c");
  expect([store().archivedGroupIds, store().groupOrder]).toEqual([["b"], ["c", "b", "a"]]);
  expect([saved(ARCHIVED), saved(ORDER)]).toEqual([["b"], ["c", "b", "a"]]);
});

it("lists Groups nobody arranged oldest first, after those that were, and saves nothing", () => {
  const made = (group_id: string, day: number) =>
    ({ group_id, title: group_id, created_at: `2026-12-0${day}T00:00:00Z` }) as GroupMeta;
  store().setGroups([made("0", 3), made("a", 2), made("b", 1)]);
  expect([store().groupOrder, saved(ORDER)]).toEqual([["b", "a", "0"], null]);
  save(ORDER, ["a", "b"]); // Another tab arranged them; its notice is still to come.
  store().setGroups([made("0", 3), made("1", 4), made("a", 2), made("b", 1)]);
  expect([store().groupOrder, saved(ORDER)]).toEqual([
    ["a", "b", "0", "1"],
    ["a", "b"],
  ]);
});

it("can still move a Group the other tab had not heard of when it saved", () => {
  list("a", "b", "new");
  save(ORDER, ["b", "a"]);
  notice(ORDER);
  expect(store().groupOrder).toEqual(["b", "a", "new"]);
  store().reorderGroupsInSection("working", 2, 0);
  expect([store().groupOrder, saved(ORDER)]).toEqual([
    ["new", "b", "a"],
    ["new", "b", "a"],
  ]);
});

it("follows a restore, and ignores other keys", () => {
  store().archiveGroup("a");
  localStorage.removeItem(ARCHIVED);
  notice(ARCHIVED);
  expect(store().archivedGroupIds).toEqual([]);
  const before = store();
  notice("cccc-theme");
  expect(store()).toBe(before);
});
