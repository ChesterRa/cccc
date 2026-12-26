// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

const mocks = vi.hoisted(() => ({ answers: vi.fn(), copy: vi.fn() }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api", () => ({ ccccAnswers: mocks.answers }));
vi.mock("../../hooks/useCopyFeedback", () => ({ useCopyFeedback: () => mocks.copy }));
import { useCcccUnreachable } from "../../hooks/useCcccUnreachable";
import { ConnectionNotice } from "./ConnectionNotice";

let hidden = false;
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  vi.clearAllMocks();
  hidden = false;
  vi.spyOn(document, "hidden", "get").mockImplementation(() => hidden);
  mocks.answers.mockResolvedValue(false);
  host = document.createElement("div");
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  vi.restoreAllMocks();
  vi.useRealTimers();
});

function Probe({ interrupted }: { interrupted: boolean }) {
  return <>{String(useCcccUnreachable(interrupted))}</>;
}
const render = (interrupted: boolean) =>
  act(async () => root.render(<Probe interrupted={interrupted} />));
const pass = (ms: number) => act(async () => vi.advanceTimersByTimeAsync(ms));
const setHidden = (value: boolean) =>
  act(async () => {
    hidden = value;
    document.dispatchEvent(new Event("visibilitychange"));
  });

it("speaks after CCCC fails to answer twice, and stops once the page is connected again", async () => {
  await render(true);
  await pass(5000);
  expect(host.textContent).toBe("false");
  await pass(3000);
  expect(host.textContent).toBe("true");
  await render(false);
  expect(host.textContent).toBe("false");
  await pass(60000);
  expect(mocks.answers).toHaveBeenCalledTimes(2);
});

it("says nothing while only the stream is down, and notices when CCCC stops later", async () => {
  mocks.answers.mockResolvedValue(true);
  await render(true);
  await pass(30000);
  expect(host.textContent).toBe("false");
  mocks.answers.mockResolvedValue(false);
  await pass(20000);
  expect(host.textContent).toBe("true");
  mocks.answers.mockResolvedValue(true);
  await pass(3000);
  expect(host.textContent).toBe("false");
});

it("does not ask from a hidden tab", async () => {
  hidden = true;
  await render(true);
  await pass(60000);
  expect(mocks.answers).not.toHaveBeenCalled();
  await setHidden(false);
  await pass(8000);
  expect(host.textContent).toBe("true");
});

it("does not add a failure from before the tab was hidden to the first one after", async () => {
  await render(true);
  await pass(5000);
  await setHidden(true);
  await setHidden(false);
  await pass(5000);
  expect(mocks.answers).toHaveBeenCalledTimes(2);
  expect(host.textContent).toBe("false");
  await pass(3000);
  expect(host.textContent).toBe("true");
});

it("keeps the notice through a hidden spell while CCCC still does not answer", async () => {
  await render(true);
  await pass(8000);
  await setHidden(true);
  await setHidden(false);
  await pass(5000);
  expect(host.textContent).toBe("true");
});

it("gives the command only on the computer that runs CCCC", async () => {
  await act(async () => root.render(<ConnectionNotice host="127.0.0.1" />));
  expect(host.textContent).toContain("connectionLost.here");
  host.querySelector("button")!.click();
  expect(mocks.copy.mock.calls[0][0]).toBe("cccc");
  await act(async () => root.render(<ConnectionNotice host="cafe.example.com" />));
  expect(host.textContent).toBe("connectionLost.elsewhere");
  expect(host.querySelector("button, a")).toBeNull();
});
