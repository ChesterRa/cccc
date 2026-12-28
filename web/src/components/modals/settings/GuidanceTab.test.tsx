// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

const api = vi.hoisted(() => ({
  fetchGroupPrompts: vi.fn(),
  updateGroupPrompt: vi.fn(),
  resetGroupPrompt: vi.fn(),
}));
vi.mock("../../../services/api", () => api);
vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
  Trans: ({ i18nKey }: { i18nKey: string }) => i18nKey,
}));
import { useGroupStore } from "../../../stores/useGroupStore";
import { useModalStore } from "../../../stores/useModalStore";
import { useUIStore } from "../../../stores/useUIStore";
import type { Actor } from "../../../types";
import { GuidanceTab } from "./GuidanceTab";

const prompt = (kind: string, content: string, source: "home" | "builtin") => ({
  kind,
  filename: `${kind}.md`,
  path: `/scope/${kind}.md`,
  source,
  content,
});

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.clearAllMocks();
  api.fetchGroupPrompts.mockResolvedValue({
    ok: true,
    result: {
      preamble: prompt("preamble", "Preamble body", "builtin"),
      help: prompt("help", "Shared notes", "home"),
    },
  });
  useGroupStore.setState({
    actors: [
      { id: "lead-1", title: "Lead", role: "foreman" },
      { id: "peer-1", title: "Peer One", role: "peer" },
    ] as Actor[],
  });
  api.updateGroupPrompt.mockImplementation(
    async (_group: string, kind: string, content: string) => ({
      ok: true,
      result: prompt(kind, content, "home"),
    }),
  );
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  await act(async () => root.unmount());
  host.remove();
  useGroupStore.setState({ actors: [] });
  useUIStore.setState({ webReadOnly: false });
  useModalStore.setState(useModalStore.getInitialState(), true);
});
const mount = () => act(async () => root.render(<GuidanceTab isDark={false} groupId="g" />));
// The two texts CCCC gives every agent, folded below the three places.
const cards = () => [...host.querySelectorAll("details [data-settings-card]")];
const button = (label: string, scope: ParentNode = host) =>
  [...scope.querySelectorAll<HTMLButtonElement>("button")].find((b) => b.textContent === label)!;
const place = (label: string) =>
  [...host.querySelectorAll<HTMLElement>("[data-settings-row]")].find((row) =>
    row.textContent?.includes(label),
  )!;
const member = (name: string) =>
  [...host.querySelectorAll("li")].find((row) => row.textContent?.includes(name))!;
const type = async (textarea: HTMLTextAreaElement, value: string) =>
  act(async () => {
    Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
      textarea,
      value,
    );
    textarea.dispatchEvent(new Event("input", { bubbles: true }));
  });

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

const groupPrompts = (group: string) => ({
  ok: true,
  result: {
    preamble: prompt("preamble", `${group} preamble`, "home"),
    help: prompt("help", `${group} help`, "home"),
  },
});
const renderGroup = (groupId: string) =>
  act(async () => root.render(<GuidanceTab isDark={false} groupId={groupId} />));

it("gives each prompt card its own actions and resets only a saved override", async () => {
  await mount();
  const [preambleCard, helpCard] = cards();
  const actionLabels = (card: Element) => {
    const header = card.querySelector("h3")!.parentElement!.parentElement!;
    return [...header.querySelectorAll("button")].map((b) => b.textContent);
  };
  // The builtin preamble has no override file to delete; the help override does.
  expect(actionLabels(preambleCard)).toEqual(["guidance.expand"]);
  expect(actionLabels(helpCard)).toEqual(["guidance.expand", "common:reset"]);
  expect(button("common:reset", helpCard).disabled).toBe(false);
  expect(preambleCard.textContent).toContain("/scope/preamble.md");

  vi.stubGlobal(
    "confirm",
    vi.fn(() => false),
  );
  await act(async () => button("common:reset", helpCard).click());
  expect(window.confirm).toHaveBeenCalledWith(
    "automation.resetGuidanceConfirm\n\nguidance.resetRoles",
  );
  expect(api.resetGroupPrompt).not.toHaveBeenCalled();
});

it("shows Save and Discard only for a changed prompt and discards just that prompt", async () => {
  await mount();
  const [preambleCard, helpCard] = cards();
  for (const card of [preambleCard, helpCard]) {
    expect(button("common:save", card)).toBeUndefined();
    expect(button("guidance.discardChanges", card)).toBeUndefined();
  }
  const preamble = preambleCard.querySelector("textarea")!;
  const saved = preamble.value;
  await type(preamble, "Draft preamble");
  expect(button("common:save", preambleCard).disabled).toBe(false);
  expect(button("guidance.discardChanges", preambleCard).disabled).toBe(false);
  expect(button("common:save", helpCard)).toBeUndefined();
  const discard = button("guidance.discardChanges", preambleCard);
  await act(async () => {
    discard.focus();
    discard.click();
  });
  expect(preambleCard.querySelector("textarea")!.value).toBe(saved);
  expect(document.activeElement).toBe(preamble);
  expect(button("common:save", preambleCard)).toBeUndefined();
  expect(api.fetchGroupPrompts).toHaveBeenCalledTimes(1);
});

it("copies the full displayed prompt path", async () => {
  const writeText = vi.fn().mockResolvedValue(undefined);
  vi.stubGlobal("navigator", { clipboard: { writeText } });
  await mount();
  const copy = cards()[0].querySelector<HTMLButtonElement>('button[aria-label="common:copy"]');
  expect(copy).not.toBeNull();
  await act(async () => copy!.click());
  expect(writeText).toHaveBeenCalledWith("/scope/preamble.md");
});

it("shows what each agent was told and opens that agent to change it", async () => {
  const read = deferred<unknown>();
  api.fetchGroupPrompts.mockReturnValueOnce(read.promise);
  await mount();
  // Not read yet, so it says nothing about either of them.
  expect(member("Lead").textContent).toBe("Leadcommon:edit");
  const help = "Shared notes\n\n## @actor: peer-1\n\nCheck the record.\n";
  await act(async () =>
    read.resolve({
      ok: true,
      result: { preamble: prompt("preamble", "P", "builtin"), help: prompt("help", help, "home") },
    }),
  );
  expect(member("Lead").textContent).toBe("Leadguidance.notWrittencommon:edit");
  expect(member("Peer One").textContent).toBe("Peer OneCheck the record.common:edit");

  await act(async () => button("common:edit", member("Peer One")).click());
  expect(useModalStore.getState().editingActor?.id).toBe("peer-1");
  expect(useModalStore.getState().editingActorSection).toBe("notes");
  expect(api.fetchGroupPrompts).toHaveBeenCalledTimes(1);

  // The agent's own dialog saved another text; closing it shows that one.
  api.fetchGroupPrompts.mockResolvedValue({
    ok: true,
    result: {
      preamble: prompt("preamble", "P", "builtin"),
      help: prompt("help", help.replace("Check the record.", "Only read."), "home"),
    },
  });
  await act(async () => useModalStore.getState().setEditingActor(null));
  expect(api.fetchGroupPrompts).toHaveBeenCalledTimes(2);
  expect(member("Peer One").textContent).toContain("Only read.");
  expect(cards()[1].querySelector("textarea")!.value).toContain("Only read.");
  expect(api.updateGroupPrompt).not.toHaveBeenCalled();
});

it("leaves the settings for the constraints and for AGENTS.md", async () => {
  await mount();
  for (const [label, wanted] of [
    ["modals:context.constraints", "constraints"],
    ["AGENTS.md", "agentsMd"],
  ]) {
    await act(async () => useModalStore.getState().openModal("settings"));
    await act(async () => button("guidance.view", place(label)).click());
    const { modals, contextPlace } = useModalStore.getState();
    expect(modals.settings).toBe(false);
    expect(modals.context).toBe(true);
    expect(contextPlace).toBe(wanted);
    // Opening the panel the usual way later starts from its own first view again.
    await act(async () => useModalStore.getState().closeModal("context"));
    expect(useModalStore.getState().contextPlace).toBeNull();
  }
});

it("asks before leaving an unsaved text for one of the three places", async () => {
  await mount();
  await type(cards()[1].querySelector("textarea")!, "Unsaved help");
  const confirm = vi.fn(() => false);
  vi.stubGlobal("confirm", confirm);
  const keys = [
    button("guidance.view", place("modals:context.constraints")),
    button("common:edit", member("Lead")),
    button("guidance.view", place("AGENTS.md")),
  ];
  for (const key of keys) await act(async () => key.click());
  expect(confirm.mock.calls).toEqual(keys.map(() => ["modals:context.unsavedAnyConfirm"]));
  expect(useModalStore.getState().editingActor).toBeNull();
  expect(useModalStore.getState().modals.context).toBe(false);
  expect(cards()[1].querySelector("textarea")!.value).toBe("Unsaved help");

  confirm.mockReturnValue(true);
  await act(async () => keys[1].click());
  expect(useModalStore.getState().editingActor?.id).toBe("lead-1");
});

it("offers a read-only visitor no agent to edit", async () => {
  useUIStore.setState({ webReadOnly: true });
  await mount();
  expect(member("Peer One").querySelector("button")).toBeNull();
  expect(button("guidance.view", place("AGENTS.md"))).toBeDefined();
});

it("asks the way Reset does before an emptied text deletes the file", async () => {
  await mount();
  const helpCard = cards()[1];
  await type(helpCard.querySelector("textarea")!, " \n");
  const confirm = vi.fn(() => false);
  vi.stubGlobal("confirm", confirm);
  await act(async () => button("common:save", helpCard).click());
  expect(confirm).toHaveBeenCalledWith("automation.resetGuidanceConfirm\n\nguidance.resetRoles");
  expect(api.updateGroupPrompt).not.toHaveBeenCalled();
  expect(api.resetGroupPrompt).not.toHaveBeenCalled();
  expect(helpCard.querySelector("textarea")!.value).toBe(" \n");

  confirm.mockReturnValue(true);
  api.resetGroupPrompt.mockResolvedValue({
    ok: true,
    result: prompt("help", "Built-in help", "builtin"),
  });
  await act(async () => button("common:save", helpCard).click());
  expect(api.resetGroupPrompt).toHaveBeenCalledWith("g", "help");
  expect(helpCard.querySelector("textarea")!.value).toBe("Built-in help");
});

it("takes no typing while the texts are read again, nor when they could not be read", async () => {
  await mount();
  const boxes = () => [...host.querySelectorAll("textarea")].map((box) => box.readOnly);
  expect(boxes()).toEqual([false, false]);
  const read = deferred<unknown>();
  api.fetchGroupPrompts.mockReturnValueOnce(read.promise);
  await act(async () =>
    useModalStore.getState().openActorEditor(useGroupStore.getState().actors[0]),
  );
  await act(async () => useModalStore.getState().setEditingActor(null));
  expect(boxes()).toEqual([true, true]);
  await act(async () => read.resolve({ ok: false, error: { message: "Not now" } }));
  expect(host.querySelector('[role="alert"]')!.textContent).toBe("Not now");
  expect(boxes()).toEqual([true, true]);
});

it("asks before the settings go elsewhere with an unsaved text", async () => {
  let guard = () => true;
  await act(async () =>
    root.render(
      <GuidanceTab isDark={false} groupId="g" onBeforeLeaveChange={(next) => (guard = next)} />,
    ),
  );
  const confirm = vi.fn(() => false);
  vi.stubGlobal("confirm", confirm);
  expect(guard()).toBe(true);
  expect(confirm).not.toHaveBeenCalled();
  await type(cards()[0].querySelector("textarea")!, "Unsaved preamble");
  expect(guard()).toBe(false);
  expect(confirm).toHaveBeenCalledWith("modals:context.unsavedAnyConfirm");
  await act(async () => root.render(null));
  expect(guard()).toBe(true);
});

it("shows an agent whose ID is also a property name", async () => {
  useGroupStore.setState({ actors: [{ id: "constructor", role: "peer" }] as Actor[] });
  await mount();
  expect(member("constructor").textContent).toBe("constructorguidance.notWrittencommon:edit");
});

it("saves the whole text as written", async () => {
  await mount();
  const helpCard = cards()[1];
  const text = "Shared notes\n\n## @role: foreman\n\nLead.\n\n## @actor: peer-1\n\nCheck.\n";
  await type(helpCard.querySelector("textarea")!, text);
  await act(async () => button("common:save", helpCard).click());
  expect(api.updateGroupPrompt).toHaveBeenCalledWith("g", "help", text);
});

it("names the expanded editor and its text", async () => {
  await mount();
  for (const [index, title] of ["guidance.preambleTitle", "guidance.helpTitle"].entries()) {
    await act(async () => button("guidance.expand", cards()[index]).click());
    const dialog = document.querySelector<HTMLElement>('[role="dialog"]')!;
    expect(dialog.getAttribute("aria-label")).toBe(title);
    expect(dialog.querySelector("textarea")!.getAttribute("aria-label")).toBe(title);
    await act(async () => button("common:close", dialog).click());
  }
});

it("collapses the expanded editor from the dark area around it and keeps its draft", async () => {
  await mount();
  await type(host.querySelectorAll("textarea")[0], "Edited preamble");
  await act(async () => button("guidance.expand", cards()[0]).click());
  const dialog = document.querySelector<HTMLElement>('[role="dialog"]')!;
  // A press inside the editor leaves it open; the scrim around it collapses it.
  await act(async () => {
    dialog.querySelector("textarea")!.dispatchEvent(new Event("pointerdown", { bubbles: true }));
  });
  expect(document.querySelector('[role="dialog"]')).not.toBeNull();
  await act(async () => {
    dialog
      .querySelector(".glass-overlay")!
      .dispatchEvent(new Event("pointerdown", { bubbles: true }));
  });
  expect(document.querySelector('[role="dialog"]')).toBeNull();
  expect(host.querySelectorAll("textarea")[0].value).toBe("Edited preamble");
});

it("does not let a late Group A read replace Group B guidance or become its saved content", async () => {
  const oldRead = deferred<ReturnType<typeof groupPrompts>>();
  api.fetchGroupPrompts.mockImplementation((group: string) =>
    group === "A" ? oldRead.promise : Promise.resolve(groupPrompts(group)),
  );
  await renderGroup("A");
  await renderGroup("B");
  expect(host.querySelectorAll("textarea")[0].value).toBe("B preamble");
  await act(async () => oldRead.resolve(groupPrompts("A")));
  expect(host.querySelectorAll("textarea")[0].value).toBe("B preamble");
  // B's text is still its saved text, so the late A read did not become the baseline.
  expect(button("common:save", cards()[0])).toBeUndefined();
  await type(host.querySelectorAll("textarea")[0], "B preamble edited");
  await act(async () => button("common:save", cards()[0]).click());
  expect(api.updateGroupPrompt).toHaveBeenCalledWith("B", "preamble", "B preamble edited");
});

it("clears previous Group guidance while the next Group read is pending", async () => {
  const nextRead = deferred<ReturnType<typeof groupPrompts>>();
  api.fetchGroupPrompts.mockImplementation((group: string) =>
    group === "B" ? nextRead.promise : Promise.resolve(groupPrompts(group)),
  );
  await renderGroup("A");
  await type(host.querySelectorAll("textarea")[0], "Unsaved A draft");
  await renderGroup("B");
  expect(host.querySelectorAll("textarea")[0].value).toBe("");
  expect(button("common:save", cards()[0])).toBeUndefined();
  await act(async () => nextRead.resolve(groupPrompts("B")));
  expect(host.querySelectorAll("textarea")[0].value).toBe("B preamble");
});

it.each(["read", "save"] as const)(
  "ignores a departed Group's %s failure and busy cleanup while the current Group loads",
  async (operation) => {
    const oldOperation = deferred<
      ReturnType<typeof groupPrompts> | { ok: false; error: { message: string } }
    >();
    const nextRead = deferred<ReturnType<typeof groupPrompts>>();
    api.fetchGroupPrompts.mockImplementation((group: string) => {
      if (group === "B") return nextRead.promise;
      return operation === "read" ? oldOperation.promise : Promise.resolve(groupPrompts("A"));
    });
    api.updateGroupPrompt.mockImplementation(() => oldOperation.promise);
    await renderGroup("A");
    if (operation === "save") {
      await type(host.querySelectorAll("textarea")[0], "A edited");
      await act(async () => button("common:save", cards()[0]).click());
    }
    await renderGroup("B");
    await act(async () => oldOperation.resolve({ ok: false, error: { message: "Old A failure" } }));
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(button("guidance.expand", cards()[0]).disabled).toBe(true);
    expect(button("common:save", cards()[0])).toBeUndefined();
    await act(async () => nextRead.resolve(groupPrompts("B")));
    expect(host.querySelectorAll("textarea")[0].value).toBe("B preamble");
    // B is no longer busy; Save waits for a change.
    expect(button("guidance.expand", cards()[0]).disabled).toBe(false);
    expect(button("common:save", cards()[0])).toBeUndefined();
  },
);
