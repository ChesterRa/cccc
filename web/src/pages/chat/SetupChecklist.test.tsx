// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { SetupChecklist, type SetupChecklistProps } from "./SetupChecklist";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../hooks/useCopyFeedback", () => ({ useCopyFeedback: () => vi.fn() }));

let root: Root | null = null;
let host: HTMLDivElement | null = null;

function render(props: Partial<SetupChecklistProps>) {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  act(() => {
    root!.render(
      <SetupChecklist
        isDark={false}
        selectedGroupId="g"
        busy=""
        needsScope={false}
        needsActors={false}
        needsStart={false}
        onAddAgent={vi.fn()}
        onStartGroup={vi.fn()}
        {...props}
      />,
    );
  });
  return host;
}

afterEach(() => {
  act(() => root?.unmount());
  host?.remove();
  root = null;
  host = null;
});

describe("SetupChecklist", () => {
  for (const variant of ["compact", "full"] as const) {
    it(`points a ${variant} offline group of terminal sessions at their recovery steps`, () => {
      const open = vi.fn();
      const view = render({ needsNativeResume: true, onOpenNativeRecovery: open, variant });

      expect(view.textContent).toContain("resumeNativeSessions");
      expect(view.textContent).toContain("resumeNativeSessionsHint");
      expect(view.textContent).not.toContain("startGroup");
      const key = Array.from(view.querySelectorAll("button")).find(
        (button) => button.textContent === "showResumeSteps",
      );
      expect(key).toBeDefined();
      act(() => key!.click());
      expect(open).toHaveBeenCalledTimes(1);
    });
  }

  it("explains an offline group without a recovery key to a viewer who cannot open recovery", () => {
    const view = render({ needsNativeResume: true, variant: "compact" });

    expect(view.textContent).toContain("resumeNativeSessionsHint");
    expect(view.querySelector("button")).toBeNull();
  });

  it("shows nothing above the messages when no step is needed", () => {
    expect(render({ variant: "compact" }).textContent).toBe("");
  });
});
