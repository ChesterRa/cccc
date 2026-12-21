import { describe, expect, it } from "vite-plus/test";
import { createTaskColumnPages, EMPTY_TASK_FACETS } from "./taskBoardData";
import { deriveTaskBoardView } from "./taskBoardView";

describe("the selected task outside the current page", () => {
  const selected = { id: "T001", title: "unsaved editor source", status: "planned" };
  const details = { T001: selected };

  it.each([true, false])(
    "keeps it while selected, without changing the page (loading=%s)",
    (loading) => {
      const pages = createTaskColumnPages();
      pages.planned.loading = loading;
      const view = deriveTaskBoardView(pages, details, EMPTY_TASK_FACETS, selected.id);
      expect(view.board.planned).toEqual([selected]);
      expect(view.taskMap.get(selected.id)).toBe(selected);
      expect(pages.planned).toMatchObject({ items: [], totalCount: 0, loading });
      expect(deriveTaskBoardView(pages, details, EMPTY_TASK_FACETS).board.planned).toEqual([]);
    },
  );

  it("does not move a refreshed task back to the column in its cached detail", () => {
    const pages = createTaskColumnPages();
    const fresh = { ...selected, rev: 2, status: "active", title: "Revised" };
    pages.active.items = [fresh];
    const view = deriveTaskBoardView(pages, details, EMPTY_TASK_FACETS, selected.id);
    expect(view.board.planned).toEqual([]);
    expect(view.board.active).toEqual([fresh]);
    expect(view.taskMap.get(selected.id)).toBe(fresh);
  });
});
