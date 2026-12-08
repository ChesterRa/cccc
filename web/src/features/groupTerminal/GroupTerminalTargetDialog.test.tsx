// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { useGroupStore } from "../../stores";
import type { GroupMeta } from "../../types";
import { GroupTerminalTargetDialog } from "./GroupTerminalTargetDialog";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const initialGroups = useGroupStore.getState();
let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  localStorage.clear();
  useGroupStore.setState({
    groups: [
      { group_id: "g1", title: "Ops" },
      { group_id: "g2", title: "Design" },
    ] as GroupMeta[],
    groupOrder: ["g1", "g2"],
    archivedGroupIds: [],
    selectedGroupId: "g2",
    groupDoc: null,
    actors: [],
  });
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  useGroupStore.setState(initialGroups, true);
  localStorage.clear();
});

async function show(onChoose = vi.fn(), onCancel = vi.fn()) {
  await act(async () =>
    root.render(
      <GroupTerminalTargetDialog
        command="npm run release"
        isDark={false}
        onChoose={onChoose}
        onCancel={onCancel}
      />,
    ),
  );
  return { onChoose, onCancel };
}

const confirm = () =>
  document.querySelector<HTMLButtonElement>("button[data-group-terminal-target-confirm]")!;

it("shows the command and offers the Group on screen first", async () => {
  const { onChoose } = await show();
  expect(document.body.textContent).toContain("npm run release");
  await act(async () => confirm().click());
  expect(onChoose).toHaveBeenCalledWith("g2");
});

it("offers the first Group when the one on screen is not listed", async () => {
  useGroupStore.setState({ selectedGroupId: "" });
  const { onChoose } = await show();
  await act(async () => confirm().click());
  expect(onChoose).toHaveBeenCalledWith("g1");
});

it("cannot confirm a Group removed while the dialog is open", async () => {
  const { onChoose } = await show();
  await act(async () =>
    useGroupStore.setState({ groups: [{ group_id: "g1", title: "Ops" }] as GroupMeta[] }),
  );
  expect(confirm().disabled).toBe(true);
  await act(async () => confirm().click());
  expect(onChoose).not.toHaveBeenCalled();
});

it("brings the command to the Group the user picks, or nowhere on cancel", async () => {
  const { onChoose, onCancel } = await show();
  await act(async () =>
    document.querySelector<HTMLButtonElement>('button[role="combobox"]')!.click(),
  );
  // Radix mounts the list after the popover opens.
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
  const ops = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find((option) =>
    option.textContent?.includes("Ops"),
  )!;
  await act(async () => ops.click());
  await act(async () => confirm().click());
  expect(onChoose).toHaveBeenCalledWith("g1");

  const cancel = [...document.querySelectorAll<HTMLButtonElement>("button")].find(
    (button) => button.textContent === "common:cancel",
  )!;
  await act(async () => cancel.click());
  expect(onCancel).toHaveBeenCalledTimes(1);
});
