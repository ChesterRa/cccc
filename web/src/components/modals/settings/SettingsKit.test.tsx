// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { Actor } from "../../../types";
import { DeliveryTab } from "./DeliveryTab";
import { MessagingTab } from "./MessagingTab";
import { SettingsNavigation } from "./SettingsNavigation";
import { SettingsNumberInput, SettingsSaveBar, SettingsSwitch } from "./SettingsKit";
import { TranscriptTab } from "./TranscriptTab";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key }),
  Trans: ({ i18nKey }: { i18nKey: string }) => i18nKey,
}));

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});
const render = (node: React.ReactNode) => act(async () => root.render(node));
const click = (element: Element) => act(async () => (element as HTMLElement).click());
const transcriptProps = () => ({
  isDark: false,
  busy: false,
  groupId: "g1",
  devActors: [] as Actor[],
  terminalVisibility: "foreman" as const,
  setTerminalVisibility: vi.fn(),
  transcriptDirty: false,
  onSaveTranscriptSettings: vi.fn(),
  tailActorId: "",
  setTailActorId: vi.fn(),
  tailMaxChars: 8000,
  setTailMaxChars: vi.fn(),
  tailStripAnsi: true,
  setTailStripAnsi: vi.fn(),
  tailCompact: true,
  setTailCompact: vi.fn(),
  tailText: "",
  tailHint: "",
  tailErr: "",
  tailBusy: false,
  tailCopyInfo: "",
  onLoadTail: vi.fn(),
  onCopyTail: vi.fn(),
  onClearTail: vi.fn(),
});

describe("settings kit", () => {
  it("toggles a switch only while it is enabled", async () => {
    const onChange = vi.fn();
    await render(<SettingsSwitch checked={false} onChange={onChange} labelledBy="x" />);
    const toggle = host.querySelector('[role="switch"]')!;
    expect(toggle.getAttribute("aria-checked")).toBe("false");
    await click(toggle);
    expect(onChange).toHaveBeenCalledWith(true);
    await render(<SettingsSwitch checked onChange={onChange} labelledBy="x" disabled />);
    await click(host.querySelector('[role="switch"]')!);
    expect(onChange).toHaveBeenCalledOnce();
  });

  it("saves from the bar and blocks a second save while one runs", async () => {
    const onSave = vi.fn();
    await render(<SettingsSaveBar label="save" busy={false} onSave={onSave} />);
    await click(host.querySelector("[data-settings-save-bar] button")!);
    expect(onSave).toHaveBeenCalledOnce();
    await render(<SettingsSaveBar label="save" busy onSave={onSave} />);
    const busy = host.querySelector<HTMLButtonElement>("[data-settings-save-bar] button")!;
    expect(busy.disabled).toBe(true);
    expect(busy.textContent).toBe("common:saving");
  });

  it("can block saving without claiming a save is running", async () => {
    const onSave = vi.fn();
    await render(<SettingsSaveBar label="save" busy={false} disabled onSave={onSave} />);
    const button = host.querySelector<HTMLButtonElement>("[data-settings-save-bar] button")!;
    expect(button.disabled).toBe(true);
    expect(button.textContent).toBe("save");
    await click(button);
    expect(onSave).not.toHaveBeenCalled();
  });
});

describe("settings number field", () => {
  const type = (input: HTMLInputElement, text: string) =>
    act(async () => {
      Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!.call(input, text);
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });

  it("lets a number be cleared and retyped when the page falls back to a default", async () => {
    const seen: number[] = [];
    let held = 0;
    function Page() {
      const [chars, setChars] = useState(8000);
      held = chars;
      return (
        <SettingsNumberInput
          id="chars"
          value={chars}
          onChange={(value) => {
            seen.push(value);
            setChars(value || 8000);
          }}
        />
      );
    }
    await render(<Page />);
    const input = host.querySelector<HTMLInputElement>("#chars")!;
    expect(input.value).toBe("8000");

    // Emptied: the field stays empty and the default does not come back under
    // the cursor, so the digits typed next are the whole number.
    await type(input, "");
    expect(input.value).toBe("");
    await type(input, "1200");
    expect(input.value).toBe("1200");
    expect(held).toBe(1200);
    await act(async () => input.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));

    // Backspaced digit by digit and left empty: the page holds the number from
    // before this edit already, without waiting for the field to lose focus.
    for (const text of ["120", "12", "1", ""]) await type(input, text);
    expect(seen.slice(-4)).toEqual([120, 12, 1, 1200]);
    expect(input.value).toBe("");
    expect(held).toBe(1200);
    await act(async () => input.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
    expect(input.value).toBe("1200");
    expect(held).toBe(1200);
  });

  it("still takes a typed zero as a value", async () => {
    const onChange = vi.fn();
    await render(<SettingsNumberInput id="wait" value={900} onChange={onChange} />);
    const input = host.querySelector<HTMLInputElement>("#wait")!;
    await type(input, "0");
    expect(onChange).toHaveBeenCalledExactlyOnceWith(0);
  });

  it("follows a value changed from outside once it is not being edited", async () => {
    let set = (_: number) => {};
    function Page() {
      const [lines, setLines] = useState(200);
      set = setLines;
      return <SettingsNumberInput id="lines" value={lines} onChange={setLines} />;
    }
    await render(<Page />);
    const input = host.querySelector<HTMLInputElement>("#lines")!;
    await type(input, "350");
    await act(async () => input.dispatchEvent(new FocusEvent("focusout", { bubbles: true })));
    await act(async () => set(500));
    expect(input.value).toBe("500");
  });
});

describe("settings pages on the kit", () => {
  it("delivery: each labelled field edits its own value and the bar saves once changed", async () => {
    const onSave = vi.fn();
    function Page() {
      const [mail, setMail] = useState(1800);
      const [idle, setIdle] = useState(60);
      const [reply, setReply] = useState(900);
      return (
        <DeliveryTab
          isDark={false}
          busy={false}
          dirty={mail !== 1800 || idle !== 60 || reply !== 900}
          mailNoticeAfterSeconds={mail}
          setMailNoticeAfterSeconds={setMail}
          mailNoticeIdleAfterSeconds={idle}
          setMailNoticeIdleAfterSeconds={setIdle}
          replyNoticeAfterSeconds={reply}
          setReplyNoticeAfterSeconds={setReply}
          onSave={onSave}
        />
      );
    }
    await render(<Page />);
    const labels = [...host.querySelectorAll<HTMLLabelElement>("[data-settings-row] label")];
    expect(labels.map((label) => label.textContent)).toEqual([
      "delivery.mailNotice",
      "delivery.mailIdleNotice",
      "delivery.replyNotice",
    ]);
    const idleInput = host.querySelector<HTMLInputElement>(`#${CSS.escape(labels[1].htmlFor)}`)!;
    expect(idleInput.value).toBe("60");
    const saveButton = host.querySelector<HTMLButtonElement>("[data-settings-save-bar] button")!;
    expect(saveButton.disabled).toBe(true);
    await act(async () => {
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, "value")!.set!;
      setter.call(idleInput, "45");
      idleInput.dispatchEvent(new Event("input", { bubbles: true }));
    });
    expect(idleInput.value).toBe("45");
    expect(saveButton.disabled).toBe(false);
    await click(saveButton);
    expect(onSave).toHaveBeenCalledOnce();
  });

  it("messaging: the default recipient is a one-tap choice", async () => {
    const setDefault = vi.fn();
    await render(
      <MessagingTab
        isDark={false}
        busy={false}
        dirty={false}
        defaultSendTo="foreman"
        setDefaultSendTo={setDefault}
        onSave={vi.fn()}
      />,
    );
    const radios = [...host.querySelectorAll('[role="radio"]')];
    expect(radios.map((radio) => radio.getAttribute("aria-checked"))).toEqual(["true", "false"]);
    await click(radios[1]);
    expect(setDefault).toHaveBeenCalledWith("broadcast");
    // The saved choice is still showing, so there is nothing to save.
    expect(host.querySelector<HTMLButtonElement>("[data-settings-save-bar] button")!.disabled).toBe(
      true,
    );
  });

  it("transcript: visibility and the tail viewer remain available", async () => {
    const setVisibility = vi.fn();
    await render(<TranscriptTab {...transcriptProps()} setTerminalVisibility={setVisibility} />);
    // Every visible label must point at a real control; the actor picker is named by aria-label.
    for (const label of host.querySelectorAll("label[for]")) {
      expect(document.getElementById(label.getAttribute("for")!)).not.toBeNull();
    }
    expect(host.querySelector('[aria-label="transcript.actor"]')).not.toBeNull();
    expect(host.textContent).not.toContain("transcript.includeTail");
    expect(host.textContent).not.toContain("transcript.notificationLines");
    await click(host.querySelector('[aria-label="transcript.visibilityLabel"]')!);
    let all: HTMLElement | undefined;
    await vi.waitFor(() => {
      all = [...document.querySelectorAll<HTMLElement>('[role="option"]')].find(
        (option) => option.textContent === "transcript.visibilityAll",
      );
      expect(all).toBeDefined();
    });
    await click(all!);
    expect(setVisibility).toHaveBeenCalledWith("all");
    // Clearing sits in its own danger card and needs a chosen actor.
    const danger = host.querySelector('[data-settings-card="danger"] button') as HTMLButtonElement;
    expect(danger.disabled).toBe(true);
  });

  it("transcript: the tail viewer names agents as the member tabs do, adding the ID to a shared title", async () => {
    const devActors = [
      { id: "writer", title: "Builder", role: "foreman" },
      { id: "r1", title: "Reviewer", role: "peer" },
      { id: "r2", title: "Reviewer", role: "peer" },
    ] as Actor[];
    await render(<TranscriptTab {...transcriptProps()} devActors={devActors} />);
    await click(host.querySelector('[aria-label="transcript.actor"]')!);
    await vi.waitFor(() => {
      expect(
        [...document.querySelectorAll<HTMLElement>('[role="option"]')].map((o) => o.textContent),
      ).toEqual([
        "Builder (actors:groupRoleForeman)",
        "Reviewer · r1 (actors:groupRolePeer)",
        "Reviewer · r2 (actors:groupRolePeer)",
      ]);
    });
    // A long shared title wraps, so the ID stays on screen instead of being cut off.
    for (const option of document.querySelectorAll('[role="option"]')) {
      expect(option.querySelector(".truncate")).toBeNull();
    }
  });

  it("navigation: the scope switch is a pressed-button group, explained beside it when locked", async () => {
    const onScope = vi.fn();
    const renderNav = (globalEnabled: boolean) =>
      render(
        <SettingsNavigation
          groupId="g1"
          scope="group"
          scopeRootUrl=""
          globalEnabled={globalEnabled}
          tabs={[{ id: "delivery", label: "delivery" }]}
          activeTab="delivery"
          onScopeChange={onScope}
          onTabChange={vi.fn()}
        />,
      );
    await renderNav(false);
    const scopeSwitch = host.querySelector("[data-settings-scope-switch]") as HTMLElement;
    // The scope switch is a toggle group. The mobile page strip is a real tab list,
    // but no scope key is a tab.
    expect(scopeSwitch.getAttribute("role")).toBe("group");
    expect(scopeSwitch.querySelector("[role=tab]")).toBeNull();
    expect(host.querySelector('[data-underline-tabs][role="tablist"]')).not.toBeNull();
    const buttons = () => [...scopeSwitch.querySelectorAll<HTMLButtonElement>("button")];
    expect(buttons().map((b) => b.getAttribute("aria-pressed"))).toEqual(["true", "false"]);
    expect(buttons()[1].disabled).toBe(true);
    // The sidebar carries no "applies to" caption under the switch.
    expect(host.querySelector("[data-settings-applies-to]")).toBeNull();
    expect(host.textContent).not.toContain("navigation.appliesTo");
    await click(buttons()[1]);
    expect(onScope).not.toHaveBeenCalled();
    // The phone row always keeps a help key; the desktop sidebar shows one only while
    // the instance key is locked. Each sits beside its switch, never inside a scope key,
    // so a tap on it cannot switch scope and a disabled key does not hide it.
    const switches = [...host.querySelectorAll<HTMLElement>("[data-settings-scope-switch]")];
    expect(switches).toHaveLength(2);
    for (const group of switches) {
      expect(group.querySelector("button button, [data-scope-help-trigger]")).toBeNull();
    }
    expect(host.querySelectorAll("[data-scope-help-trigger]")).toHaveLength(2);
    const desktopHelp = host.querySelector<HTMLButtonElement>(
      "[data-settings-nav] [data-scope-help-trigger]",
    );
    expect(desktopHelp).not.toBeNull();
    // The help explains both scopes, including why the instance is locked.
    await click(desktopHelp!);
    const help = document.querySelector<HTMLElement>("[data-scope-help-popup]")!;
    expect(help.textContent).toContain("navigation.groupScopeContent");
    expect(help.textContent).toContain("navigation.globalLockedContent");

    await renderNav(true);
    expect(host.querySelectorAll("[data-scope-help-trigger]")).toHaveLength(1);
    expect(host.querySelector("[data-settings-nav] [data-scope-help-trigger]")).toBeNull();
    await click(buttons()[1]);
    expect(onScope).toHaveBeenCalledWith("global");
  });

  it("navigation: with no group open, the help says so instead of naming an empty target", async () => {
    await render(
      <SettingsNavigation
        scope="global"
        scopeRootUrl=""
        globalEnabled
        tabs={[{ id: "account", label: "account" }]}
        activeTab="account"
        onScopeChange={vi.fn()}
        onTabChange={vi.fn()}
      />,
    );
    await click(host.querySelector<HTMLButtonElement>("[data-scope-help-trigger]")!);
    const help = document.querySelector<HTMLElement>("[data-scope-help-popup]")!;
    expect(help.textContent).toContain("navigation.groupScopeNoGroup");
    expect(help.textContent).not.toContain("navigation.groupScopeContent");
  });
});
