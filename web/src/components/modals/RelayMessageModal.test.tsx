// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import * as api from "../../services/api";
import type { Actor, GroupMeta, LedgerEvent } from "../../types";
import { RelayMessageModal } from "./RelayMessageModal";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    // The chosen recipients are part of the sentence; other keys read as themselves.
    t: (key: string, options?: { tokens?: string }) =>
      options?.tokens ? `${key}: ${options.tokens}` : key,
    i18n: { language: "en" },
  }),
}));
vi.mock("../../services/api", () => ({
  fetchActors: vi.fn(async (groupId: string) => ({
    ok: true,
    result: {
      actors:
        groupId === "other" ? [{ id: "destpeer" }, { id: "otherpeer" }] : [{ id: "destpeer" }],
    },
  })),
}));

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const source: LedgerEvent = { id: "source-event", by: "user", data: { text: "Original message" } };
const groups: GroupMeta[] = [{ group_id: "source" }, { group_id: "destination" }];

beforeEach(() => {
  vi.clearAllMocks();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

async function render(destinations: GroupMeta[], onSubmit = vi.fn(), srcEvent = source) {
  await act(async () => {
    root.render(
      <RelayMessageModal
        isOpen
        busy={false}
        srcGroupId="source"
        srcEvent={srcEvent}
        srcActors={[]}
        groups={destinations}
        onCancel={() => {}}
        onSubmit={onSubmit}
      />,
    );
  });
  return onSubmit;
}

function button(text: string): HTMLButtonElement {
  const found = [...host.querySelectorAll("button")].find(
    (element) => element.textContent === text,
  );
  if (!found) throw new Error(`Missing button ${text}`);
  return found;
}

async function selectDestination(label: string) {
  const trigger = host.querySelector<HTMLButtonElement>('button[role="combobox"]')!;
  await act(async () => trigger.click());
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  const option = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
    (element) => element.textContent === label,
  );
  if (!option) throw new Error(`Missing destination ${label}`);
  await act(async () => option.click());
}

async function click(text: string) {
  await act(async () => button(text).click());
}

async function writeNote(value: string) {
  const note = host.querySelector<HTMLTextAreaElement>("textarea")!;
  await act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(note, value);
    note.dispatchEvent(new Event("input", { bubbles: true }));
  });
}

function fileBoxes() {
  return [...host.querySelectorAll<HTMLInputElement>('[data-relay-files] input[type="checkbox"]')];
}

// The second and third files hold the same bytes, so they share one stored path.
const files = [
  { path: "state/blobs/a", title: "export.csv" },
  { path: "state/blobs/b", title: "notes.md" },
  { path: "state/blobs/b", title: "copy of notes.md" },
];
const withFiles = (text: string): LedgerEvent => ({
  id: "source-event",
  by: "dev",
  data: { text, attachments: files },
});

it("starts in the source group with nobody chosen, and sends only to the chosen", async () => {
  const onSubmit = await render(groups);
  expect(host.querySelector('button[role="combobox"]')!.textContent).toBe("relay.thisGroup");
  expect(api.fetchActors).toHaveBeenCalledExactlyOnceWith("source", false);
  expect(host.querySelector('[data-relay-recipient-row] [aria-pressed="true"]')).toBeNull();
  expect(host.textContent).toContain("relay.chooseRecipients");
  expect(button("relay.relay").disabled).toBe(true);
  await click("relay.relay");
  expect(onSubmit).not.toHaveBeenCalled();

  await click("destpeer");
  await click("@foreman");
  await click("destpeer");
  await writeNote("context");
  await click("relay.relay");
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith("source", ["@foreman"], "context", []);
});

it("works in the only group there is", async () => {
  const onSubmit = await render([{ group_id: "source" }]);
  expect(host.querySelector<HTMLButtonElement>('button[role="combobox"]')?.disabled).toBe(false);
  await click("destpeer");
  await click("relay.relay");
  expect(onSubmit).toHaveBeenCalledWith("source", ["destpeer"], "", []);
});

it("keeps the choice when the current group is picked again", async () => {
  await render(groups);
  await click("destpeer");
  await selectDestination("relay.thisGroup");
  expect(button("destpeer").getAttribute("aria-pressed")).toBe("true");
  expect(api.fetchActors).toHaveBeenCalledTimes(1);
});

it.each(["destpeer", "@all"])("clears %s when the group changes", async (chosen) => {
  const onSubmit = await render([...groups, { group_id: "other" }]);
  await click(chosen);
  await selectDestination("other");
  // The same ID in the new group is a different member and must not be inherited.
  expect(button(chosen).getAttribute("aria-pressed")).toBe("false");
  expect(button("relay.relay").disabled).toBe(true);
  await click("otherpeer");
  await click("relay.relay");
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith("other", ["otherpeer"], "", []);
});

it("still offers the group roles when the new group's members cannot be read", async () => {
  const onSubmit = await render([...groups, { group_id: "other" }]);
  vi.mocked(api.fetchActors).mockResolvedValueOnce({
    ok: false,
    error: { code: "unavailable", message: "fixture failure" },
  });
  await selectDestination("other");
  expect(button("relay.relay").disabled).toBe(true);
  await click("@all");
  await click("relay.relay");
  expect(onSubmit).toHaveBeenCalledWith("other", ["@all"], "", []);
});

it("Reset clears the recipients, which leaves nothing to send to", async () => {
  await render(groups);
  expect(button("common:reset").disabled).toBe(true);
  await click("destpeer");
  await click("common:reset");
  expect(button("destpeer").getAttribute("aria-pressed")).toBe("false");
  expect(button("relay.relay").disabled).toBe(true);
});

it("sends no file until one is ticked, telling same-content files apart", async () => {
  const onSubmit = await render(groups, vi.fn(), withFiles("Done"));
  await click("destpeer");
  await click("relay.relay");
  expect(onSubmit).toHaveBeenLastCalledWith("source", ["destpeer"], "", []);
  expect(fileBoxes().map((box) => box.checked)).toEqual([false, false, false]);
  await act(async () => fileBoxes()[2].click());
  expect(fileBoxes().map((box) => box.checked)).toEqual([false, false, true]);
  await click("relay.relay");
  expect(onSubmit).toHaveBeenLastCalledWith("source", ["destpeer"], "", [files[2]]);
});

it("sends a ticked file alone when neither the message nor the note has text", async () => {
  const onSubmit = await render(groups, vi.fn(), withFiles(""));
  expect(host.textContent).not.toContain("relay.emptyMessage");
  await click("destpeer");
  expect(button("relay.relay").disabled).toBe(true);
  await act(async () => fileBoxes()[0].click());
  await click("relay.relay");
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith("source", ["destpeer"], "", [files[0]]);
});

it("says files stay behind, and sends none, when the forward leaves the group", async () => {
  const onSubmit = await render(groups, vi.fn(), withFiles("Done"));
  await act(async () => fileBoxes()[0].click());
  await selectDestination("destination");
  expect(fileBoxes()).toHaveLength(0);
  expect(host.textContent).toContain("relay.filesStay");
  await click("destpeer");
  await click("relay.relay");
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith("destination", ["destpeer"], "", []);
});

it("previews the text as it is sent, with its author and the sender's perspective", async () => {
  await render(groups, vi.fn(), {
    id: "source-event",
    by: "dev",
    data: { text: "Done", insight: "Zero totals are skipped" },
  });
  expect(host.textContent).toContain(
    "Original message (from dev):\nDone\n\nOriginal sender perspective (quoted from dev):\nZero totals are skipped",
  );
});

it.each([
  { groupTop: 240, fits: true },
  { groupTop: 120, fits: false },
])(
  "keeps the focused group visible when revealing the recipients (fits: $fits)",
  async ({ groupTop, fits }) => {
    vi.spyOn(window, "matchMedia").mockImplementation((query) => ({
      matches: query.includes("max-width"),
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));
    vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(
      function (this: HTMLElement) {
        return this.matches(".min-h-0.flex-1.overflow-y-auto") ? 300 : 0;
      },
    );
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
      function (this: HTMLElement) {
        const scroll = host.querySelector<HTMLElement>(".min-h-0.flex-1.overflow-y-auto");
        // The real modal opens at 95% scale; scrolling itself is in unscaled CSS pixels.
        const offset = (scroll?.scrollTop ?? 0) * 0.95;
        if (this === scroll) return new DOMRect(0, 100, 300, 285);
        if (this.matches('button[role="combobox"]'))
          return new DOMRect(10, groupTop - offset, 200, 40);
        if (this.textContent === "@all") return new DOMRect(10, 393 - offset, 55, 40);
        return new DOMRect();
      },
    );

    await render(groups);
    await act(async () => new Promise((resolve) => setTimeout(resolve, 80)));
    const scroll = host.querySelector<HTMLElement>(".min-h-0.flex-1.overflow-y-auto")!;
    const destination = host.querySelector<HTMLButtonElement>('button[role="combobox"]')!;
    expect(document.activeElement).toBe(destination);
    expect(destination.getBoundingClientRect().top).toBeGreaterThanOrEqual(100);
    if (fits) {
      expect(scroll.scrollTop).toBeGreaterThan(0);
      expect(button("@all").getBoundingClientRect().bottom).toBeLessThanOrEqual(385);
    } else {
      expect(scroll.scrollTop).toBe(0);
    }
  },
);

it("names the source by its Group title and sender, with the IDs in the hover tip", async () => {
  // The destination has a member with the sender's ID: the source line must not borrow its name.
  vi.mocked(api.fetchActors).mockImplementation(
    async () =>
      ({ ok: true, result: { actors: [{ id: "peer", title: "Destination Peer" }] } }) as never,
  );
  const srcActors: Actor[] = [{ id: "peer", title: "Source Peer" }];
  await act(async () => {
    root.render(
      <RelayMessageModal
        isOpen
        busy={false}
        srcGroupId="source"
        srcEvent={{ id: "source-event", by: "peer", data: { text: "Original message" } }}
        srcActors={srcActors}
        groups={[
          { group_id: "source", title: "Source Group" },
          { group_id: "destination", title: "Destination Group" },
        ]}
        onCancel={() => {}}
        onSubmit={vi.fn()}
      />,
    );
  });
  await act(async () => new Promise((resolve) => setTimeout(resolve, 0)));
  const line = host.querySelector<HTMLElement>("[data-relay-source]");
  expect(line?.textContent).toBe("Source Group · Source Peer");
  expect(line?.title).toBe("source · source-event · peer");
});

it("lists the destination's members by name, as the composer does, and still sends their IDs", async () => {
  vi.mocked(api.fetchActors).mockImplementation(
    async () =>
      ({
        ok: true,
        result: {
          actors: [
            { id: "peer1", title: "Reviewer" },
            { id: "peer2", title: "Reviewer" },
            { id: "lead", title: "" },
          ],
        },
      }) as never,
  );
  const onSubmit = vi.fn();
  await act(async () => {
    root.render(
      <RelayMessageModal
        isOpen
        busy={false}
        srcGroupId="source"
        srcEvent={{ id: "source-event", by: "user", data: { text: "Original message" } }}
        srcActors={[]}
        groups={[{ group_id: "source", title: "Source Group" }]}
        onCancel={() => {}}
        onSubmit={onSubmit}
      />,
    );
  });
  await act(async () => new Promise((resolve) => setTimeout(resolve, 0)));
  const chips = [
    ...host.querySelectorAll<HTMLButtonElement>("[data-relay-recipient-row] button"),
  ].filter((chip) => !chip.title.startsWith("@"));
  // Members with the same name are told apart by ID; one without a name shows its ID.
  expect(chips.map((chip) => [chip.title, chip.textContent])).toEqual([
    ["lead", "lead"],
    ["peer1", "Reviewer · peer1"],
    ["peer2", "Reviewer · peer2"],
  ]);
  // Nothing is chosen yet, so the names so far come from the keys alone.
  expect(host.textContent).not.toContain("relay.selectedTokens");
  await act(async () => chips[1]!.click());
  expect(host.textContent).toContain("relay.selectedTokens: Reviewer · peer1");
  await click("relay.relay");
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith("source", ["peer1"], "", []);
});

it("distinguishes a literal title from a second member’s qualified name", async () => {
  // The third member's own name equals what the second would be shown as.
  vi.mocked(api.fetchActors).mockImplementation(
    async () =>
      ({
        ok: true,
        result: {
          actors: [
            { id: "peer1", title: "Reviewer" },
            { id: "peer2", title: "Reviewer" },
            { id: "peer3", title: "Reviewer · peer2" },
          ],
        },
      }) as never,
  );
  const onSubmit = await render([{ group_id: "source" }]);
  const chips = [
    ...host.querySelectorAll<HTMLButtonElement>("[data-relay-recipient-row] button"),
  ].filter((chip) => !chip.title.startsWith("@"));
  expect(chips.map((chip) => chip.textContent)).toEqual([
    "Reviewer · peer1",
    "Reviewer · peer2",
    "Reviewer · peer2 · peer3",
  ]);
  await act(async () => chips[2]!.click());
  expect(host.textContent).toContain("relay.selectedTokens: Reviewer · peer2 · peer3");
  await click("relay.relay");
  expect(onSubmit).toHaveBeenCalledExactlyOnceWith("source", ["peer3"], "", []);
});

it("names the user's own message as the chat does", async () => {
  await render(groups);
  const line = host.querySelector<HTMLElement>("[data-relay-source]");
  expect(line?.textContent).toBe("source · messageAuthorYou");
});
