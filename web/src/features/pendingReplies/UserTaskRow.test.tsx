// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { PendingSummaryContext } from "./context";
import { PendingInbox } from "./PendingInbox";
import type { Summary } from "./usePendingSummary";
import { useUIStore } from "../../stores/useUIStore";
import type { GroupMeta, LedgerEvent } from "../../types";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: { name?: string }) =>
      options?.name ? `${key}:${options.name}` : key,
    i18n: { language: "en" },
  }),
}));
const mocks = vi.hoisted(() => ({ page: vi.fn(), window: vi.fn(), done: vi.fn() }));
vi.mock("../../services/api/pendingReplies", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/pendingReplies")>()),
  fetchPendingReplies: mocks.page,
  markUserStepDone: mocks.done,
}));
vi.mock("../../services/api/messaging", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../services/api/messaging")>()),
  fetchMessageWindow: mocks.window,
}));

const M1 = "1".repeat(32);
const M2 = "2".repeat(32);
const message = (id: string, text: string): LedgerEvent => ({
  id,
  group_id: "g1",
  kind: "chat.message",
  by: "peer",
  ts: "2027-01-01T10:00:00Z",
  data: { to: ["user"], message_mode: "send", text },
});
const found = (id: string, text: string) => ({
  ok: true,
  result: {
    center_id: id,
    center_index: 0,
    events: [message(id, text)],
    has_more_before: false,
    has_more_after: false,
    count: 1,
  },
});
const failure = (code: string) => ({ ok: false, error: { code, message: code } });
const summaryWith = (rev: number, instructions = [M1, M2]): Summary => ({
  state: "fresh",
  pending: 0,
  revision: "r1",
  tasks: {
    state: "fresh",
    count: 1,
    items: [
      {
        taskId: "T5",
        title: "Push the SDK",
        assignee: "peer",
        assigneeName: "Writer",
        rev,
        instructions,
        replyTarget: { id: "peer", name: "Writer" },
      },
    ],
  },
});

let host: HTMLDivElement;
let root: Root;
const refresh = vi.fn();
const ask = vi.fn();
const details = vi.fn();

async function render(summary: Summary, state: GroupMeta["state"] = "active", other?: Summary) {
  const groups = [{ group_id: "g1", title: "Work", state } as GroupMeta];
  if (other) groups.push({ group_id: "g2", title: "Other", state } as GroupMeta);
  const summaries: Record<string, Summary> = { g1: summary };
  if (other) summaries.g2 = other;
  await act(async () =>
    root.render(
      <PendingSummaryContext.Provider value={{ summaries, refresh }}>
        <PendingInbox
          orderedGroups={groups}
          archivedGroupIds={[]}
          isDark={false}
          groupLabelById={{}}
          onOpenSidebar={() => {}}
          onOpenGroup={() => {}}
          onOpenMessage={() => {}}
          onOpenTaskDetails={details}
          onViewTaskConversation={ask}
        />
      </PendingSummaryContext.Provider>,
    ),
  );
}

const row = () =>
  host.querySelector<HTMLButtonElement>('[data-user-task="T5"] button[aria-expanded]');
const doneButton = () => host.querySelector<HTMLButtonElement>('[data-user-task-done="T5"]');
const retryButton = () =>
  [...host.querySelectorAll("button")].find((node) => node.textContent === "common:retry");
const instruction = (id: string) =>
  host.querySelector(`[data-user-task-instruction="${id}"]`)?.textContent ?? "";
const click = async (node: HTMLElement | null | undefined) => {
  expect(node).toBeTruthy();
  await act(async () => node!.click());
};

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  mocks.page.mockReset();
  mocks.window.mockReset();
  mocks.done.mockReset();
  refresh.mockReset();
  ask.mockReset();
  details.mockReset();
  useUIStore.setState({ showPendingPrompts: true, notice: null });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

it("opens details for the right Group even when two collapsed rows share a task ID", async () => {
  await render(summaryWith(3), "active", summaryWith(1));
  const second = host.querySelector('[data-pending-inbox-group="g2"]')!;
  const button = second.querySelector<HTMLButtonElement>('[data-user-task-details="T5"]')!;
  const toggle = second.querySelector("button[aria-expanded]")!;
  expect(button.parentElement).toBe(toggle.parentElement);
  expect(button.textContent).toBe("chat:taskView.details");
  await click(button);
  expect(details.mock.calls).toEqual([["g2", "T5"]]);
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(mocks.window).not.toHaveBeenCalled();
  expect(mocks.done).not.toHaveBeenCalled();
  expect(ask).not.toHaveBeenCalled();
});

it("lists a Group that has only tasks, without reading requests, and shows the instructions as sent", async () => {
  mocks.window.mockImplementation(async (_group: string, id: string) =>
    found(id, id === M1 ? "Run the push" : "git push origin main"),
  );
  await render(summaryWith(3));
  expect(host.querySelector('[data-pending-inbox-group="g1"]')).toBeTruthy();
  expect(mocks.page).not.toHaveBeenCalled();
  expect(row()?.textContent).toContain("T5");
  expect(row()?.textContent).toContain("Push the SDK");
  // Named as the task board names the member; the ID stays for addressing it.
  expect(row()?.textContent).toContain("userTaskAssignee:Writer");
  // Closed: nothing read, nothing to mark.
  expect(row()?.getAttribute("aria-expanded")).toBe("false");
  expect(mocks.window).not.toHaveBeenCalled();
  expect(doneButton()).toBeNull();

  await click(row());
  expect(mocks.window).toHaveBeenCalledTimes(2);
  expect(
    mocks.window.mock.calls.map((call) => [call[0], call[1], call[2].before, call[2].after]),
  ).toEqual([
    ["g1", M1, 0, 0],
    ["g1", M2, 0, 0],
  ]);
  expect(instruction(M1)).toContain("Run the push");
  expect(instruction(M2)).toContain("git push origin main");
  expect(doneButton()?.disabled).toBe(false);
});

it("marks the step done for the revision on screen, says what happened, and reads the list again", async () => {
  mocks.window.mockImplementation(async (_group: string, id: string) => found(id, id));
  mocks.done.mockResolvedValueOnce({
    ok: true,
    result: { task_id: "T5", rev: 4, notification: "recorded" },
  });
  await render(summaryWith(3));
  await click(row());
  await click(doneButton());
  expect(mocks.done).toHaveBeenCalledWith("g1", "T5", 3);
  expect(useUIStore.getState().notice?.message).toBe("userTaskMarked");
  expect(refresh).toHaveBeenCalledTimes(1);
  // Marked: the button stays off until the list read again drops the row.
  expect(doneButton()?.disabled).toBe(true);

  // Handed back at a later revision, it can be marked again. No member could be told this time:
  // the page says so, and does not try again.
  await render(summaryWith(5));
  expect(doneButton()?.disabled).toBe(false);
  mocks.done.mockResolvedValueOnce({
    ok: true,
    result: { task_id: "T5", rev: 6, notification: "failed" },
  });
  await click(doneButton());
  expect(useUIStore.getState().notice?.message).toBe("userTaskMarkedNotNotified");
  expect(doneButton()?.disabled).toBe(true);

  // The step changed meanwhile: read again, never marked with a newer revision.
  await render(summaryWith(7));
  mocks.done.mockResolvedValueOnce(failure("task_conflict"));
  await click(doneButton());
  expect(useUIStore.getState().notice?.message).toBe("userTaskChanged");
  expect(doneButton()?.disabled).toBe(false);

  // A lost or unconfirmed answer is not taken for a marked step.
  mocks.done.mockRejectedValueOnce(new Error("offline"));
  await click(doneButton());
  expect(useUIStore.getState().notice?.message).toBe("userTaskMarkUnconfirmed");
  mocks.done.mockResolvedValueOnce(failure("unconfirmed_receipt"));
  await click(doneButton());
  expect(useUIStore.getState().notice?.message).toBe("userTaskMarkUnconfirmed");
  expect(doneButton()?.disabled).toBe(false);
  expect(mocks.done.mock.calls.map((call) => call[2])).toEqual([3, 5, 7, 7, 7]);
  expect(refresh).toHaveBeenCalledTimes(5);
});

it("says that a paused or stopped Group's member was not woken", async () => {
  mocks.window.mockImplementation(async (_group: string, id: string) => found(id, id));
  mocks.done.mockResolvedValue({
    ok: true,
    result: { task_id: "T5", rev: 4, notification: "recorded" },
  });
  await render(summaryWith(3), "paused");
  await click(row());
  await click(doneButton());
  expect(useUIStore.getState().notice?.message).toBe("userTaskMarkedStopped");
});

it("never offers to mark a step whose message is gone, nor one whose version was not shown in full", async () => {
  // Gone: marked as such, never replaced by another message.
  mocks.window.mockImplementation(async (_group: string, id: string) =>
    id === M2 ? failure("event_not_found") : found(id, id),
  );
  await render(summaryWith(3));
  await click(row());
  expect(instruction(M2)).toBe("userTaskInstructionMissing");
  expect(doneButton()?.disabled).toBe(true);

  // A near match is another message.
  await click(row());
  mocks.window.mockImplementation(async (_group: string, id: string) =>
    id === M2 ? found("3".repeat(32), "another") : found(id, id),
  );
  await click(row());
  expect(instruction(M2)).toBe("userTaskInstructionMissing");
  expect(doneButton()?.disabled).toBe(true);
});

it("offers a single retry beside the failed instructions, separate from marking done", async () => {
  mocks.window.mockResolvedValue(failure("NETWORK_ERROR"));
  await render(summaryWith(3));
  await click(row());
  const retries = [...host.querySelectorAll("button")].filter(
    (button) => button.textContent === "common:retry",
  );
  expect(retries).toHaveLength(1);
  expect(retries[0].previousElementSibling?.getAttribute("data-user-task-instruction")).toBe(M1);
  expect(doneButton()?.disabled).toBe(true);
  mocks.window.mockImplementation(async (_group: string, id: string) => found(id, id));
  await click(retries[0]);
  expect(retryButton()).toBeUndefined();
  expect(doneButton()?.disabled).toBe(false);
  expect(mocks.done).not.toHaveBeenCalled();
});

it("keeps the button off after a failed read until this version has been shown once", async () => {
  mocks.window.mockImplementation(async (_group: string, id: string) =>
    id === M2 ? failure("NETWORK_ERROR") : found(id, id),
  );
  await render(summaryWith(3));
  await click(row());
  expect(instruction(M2)).toBe("userTaskInstructionUnavailable");
  expect(doneButton()?.disabled).toBe(true);

  // Read again: shown in full, so it can be marked.
  mocks.window.mockImplementation(async (_group: string, id: string) => found(id, id));
  await click(retryButton());
  expect(doneButton()?.disabled).toBe(false);

  // A later failure does not take back what was already on screen for this version.
  mocks.window.mockImplementation(async (_group: string, id: string) =>
    id === M2 ? failure("NETWORK_ERROR") : found(id, id),
  );
  await click(row());
  await click(row());
  expect(instruction(M2)).toBe("userTaskInstructionUnavailable");
  expect(doneButton()?.disabled).toBe(false);

  // A new version whose new message cannot be read: what was shown before does not count.
  const M3 = "4".repeat(32);
  mocks.window.mockImplementation(async (_group: string, id: string) =>
    id === M3 ? failure("NETWORK_ERROR") : found(id, id),
  );
  await render(summaryWith(4, [M1, M3]));
  expect(instruction(M3)).toBe("userTaskInstructionUnavailable");
  expect(doneButton()?.disabled).toBe(true);
  mocks.window.mockImplementation(async (_group: string, id: string) => found(id, id));
  await click(retryButton());
  expect(doneButton()?.disabled).toBe(false);
  mocks.done.mockResolvedValueOnce({
    ok: true,
    result: { task_id: "T5", rev: 5, notification: "recorded" },
  });
  await click(doneButton());
  expect(mocks.done).toHaveBeenLastCalledWith("g1", "T5", 4);
});

it("forgets that a version was shown once one of its messages is found gone", async () => {
  mocks.window.mockImplementation(async (_group: string, id: string) => found(id, id));
  await render(summaryWith(3));
  await click(row());
  expect(doneButton()?.disabled).toBe(false);

  // Read again: the second message is now gone.
  mocks.window.mockImplementation(async (_group: string, id: string) =>
    id === M2 ? failure("event_not_found") : found(id, id),
  );
  await click(row());
  await click(row());
  expect(instruction(M2)).toBe("userTaskInstructionMissing");
  expect(doneButton()?.disabled).toBe(true);

  // A failed read after that does not bring back the earlier view.
  mocks.window.mockImplementation(async (_group: string, id: string) =>
    id === M2 ? failure("NETWORK_ERROR") : found(id, id),
  );
  await click(row());
  await click(row());
  expect(instruction(M2)).toBe("userTaskInstructionUnavailable");
  expect(doneButton()?.disabled).toBe(true);
});
