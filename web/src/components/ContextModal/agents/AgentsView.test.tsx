// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it } from "vite-plus/test";
import type { AgentState } from "../../../types";
import { createContextModalUi } from "../ui";
import { AgentsView } from "./AgentsView";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

it("counts the reports that have blockers, however many each one lists", () => {
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const agents = [
    { id: "peer1", hot: { blockers: ["Waiting for the key", "The build is red"] } },
    { id: "peer2", hot: { blockers: [] } },
  ] as unknown as AgentState[];
  try {
    act(() =>
      root.render(
        <AgentsView
          agents={agents}
          tr={(key, fallback, vars) =>
            (fallback || key).replace("{{count}}", String(vars?.count ?? ""))
          }
          ui={createContextModalUi(false)}
        />,
      ),
    );
    expect(host.textContent).toContain("Reports with blockers: 1");
    expect(host.textContent).toContain("Waiting for the key");
    expect(host.textContent).toContain("The build is red");
  } finally {
    act(() => root.unmount());
    host.remove();
  }
});
