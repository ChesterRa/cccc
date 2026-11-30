// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import type { AutomationRule } from "../../../types";
import { AutomationRuleEditor } from "./AutomationRuleEditor";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, fallbackOrOptions?: unknown) =>
      typeof fallbackOrOptions === "string" ? fallbackOrOptions : key,
  }),
}));

const rule: AutomationRule = {
  id: "standup",
  enabled: true,
  scope: "group",
  to: ["@foreman"],
  trigger: { kind: "interval", every_seconds: 7200 },
  action: { kind: "notify", message: "Stand up" },
};

function render(onClose = vi.fn()) {
  const host = document.createElement("div");
  document.body.append(host);
  const root: Root = createRoot(host);
  act(() => {
    root.render(
      <AutomationRuleEditor
        isDark={false}
        ruleDraft={rule}
        ruleStatus={{}}
        isNewRule={false}
        errorMessage=""
        saveBusy={false}
        snippetIds={[]}
        snippets={{}}
        actorTargetOptions={[]}
        oneShotMode="after"
        oneShotAfterMinutes={30}
        onRuleChange={() => {}}
        onClose={onClose}
        onSetRulesErr={() => {}}
        onSetOneShotMode={() => {}}
        onSetOneShotAfterMinutes={() => {}}
        onSave={() => {}}
      />,
    );
  });
  return { host, root, onClose };
}

describe("AutomationRuleEditor page", () => {
  let host: HTMLDivElement | undefined;
  let root: Root | undefined;

  afterEach(async () => {
    const current = root;
    if (current) await act(async () => current.unmount());
    host?.remove();
    document.body.innerHTML = "";
    host = undefined;
    root = undefined;
  });

  it("renders inline with the shared settings save bar", () => {
    const onClose = vi.fn();
    const rendered = render(onClose);
    host = rendered.host;
    root = rendered.root;
    expect(
      host.querySelector("[data-automation-rule-editor] [data-settings-save-bar]"),
    ).not.toBeNull();
    expect(document.querySelector('[role="dialog"], .glass-overlay')).toBeNull();
    expect(onClose).not.toHaveBeenCalled();
  });

  it("returns through its explicit back button", () => {
    const onClose = vi.fn();
    const rendered = render(onClose);
    host = rendered.host;
    root = rendered.root;
    const close = [...document.querySelectorAll<HTMLButtonElement>("button")].find(
      (button) => button.textContent === "automation.backToRules",
    )!;
    act(() => close.click());
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it("leaves Escape to the containing Settings dialog", async () => {
    const onClose = vi.fn();
    const rendered = render(onClose);
    host = rendered.host;
    root = rendered.root;
    await act(async () => {
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    });
    expect(onClose).not.toHaveBeenCalled();
  });
});
