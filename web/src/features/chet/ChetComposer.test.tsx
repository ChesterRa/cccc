// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { ChetComposer } from "./ChetComposer";
import { setComposerSendKey } from "../../stores/composerSendKey";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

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
  setComposerSendKey("mod_enter");
});

const render = (onSend: () => void) =>
  act(async () =>
    root.render(
      <ChetComposer
        draft="Draft"
        storageAvailable={true}
        problem={null}
        duplicateRisk={false}
        onText={() => undefined}
        onSend={onSend}
        onDismissProblem={() => undefined}
        onReviewRecovery={() => undefined}
      />,
    ),
  );

const press = (init: KeyboardEventInit) =>
  act(async () => {
    host
      .querySelector("textarea")!
      .dispatchEvent(
        new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true, ...init }),
      );
  });

it("default preference: bare Enter does not send, Ctrl+Enter does", async () => {
  const onSend = vi.fn();
  await render(onSend);
  await press({});
  expect(onSend).not.toHaveBeenCalled();
  await press({ ctrlKey: true });
  expect(onSend).toHaveBeenCalledTimes(1);
  await press({ metaKey: true });
  expect(onSend).toHaveBeenCalledTimes(2);
});

it("enter preference: bare Enter sends, Shift+Enter and Alt+Enter do not", async () => {
  setComposerSendKey("enter");
  const onSend = vi.fn();
  await render(onSend);
  await press({ shiftKey: true });
  await press({ altKey: true });
  expect(onSend).not.toHaveBeenCalled();
  await press({});
  expect(onSend).toHaveBeenCalledTimes(1);
});

it("input-method composition: no Enter variant sends in either preference", async () => {
  setComposerSendKey("enter");
  const onSend = vi.fn();
  await render(onSend);
  await press({ isComposing: true });
  // Safari can report an input method's confirming Enter by keyCode 229 alone.
  await press({ keyCode: 229 } as KeyboardEventInit);
  await press({ ctrlKey: true, isComposing: true });
  await press({ ctrlKey: true, keyCode: 229 } as KeyboardEventInit);
  expect(onSend).not.toHaveBeenCalled();
  await press({});
  expect(onSend).toHaveBeenCalledTimes(1);
});

it("follows a live preference change without remounting: title and bare Enter both update", async () => {
  const onSend = vi.fn();
  await render(onSend);
  expect(host.querySelector("textarea")!.title).toBe("chet.composer.sendHint");
  await press({});
  expect(onSend).not.toHaveBeenCalled();
  await act(async () => setComposerSendKey("enter"));
  expect(host.querySelector("textarea")!.title).toBe("chat:sendKeyEnter");
  await press({});
  expect(onSend).toHaveBeenCalledTimes(1);
  await act(async () => setComposerSendKey("mod_enter"));
  expect(host.querySelector("textarea")!.title).toBe("chet.composer.sendHint");
});

it("applies the in-page value even when persisting to storage fails", async () => {
  const onSend = vi.fn();
  await render(onSend);
  const write = vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
    throw new Error("quota");
  });
  try {
    await act(async () => setComposerSendKey("enter"));
    await press({});
    expect(onSend).toHaveBeenCalledTimes(1);
  } finally {
    write.mockRestore();
  }
});

it("mirrors the preference in the textarea title", async () => {
  const onSend = vi.fn();
  await render(onSend);
  expect(host.querySelector("textarea")!.title).toBe("chet.composer.sendHint");
  await act(async () => root.unmount());
  setComposerSendKey("enter");
  root = createRoot(host);
  await render(onSend);
  expect(host.querySelector("textarea")!.title).toBe("chat:sendKeyEnter");
});
