/** @vitest-environment happy-dom */
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { AcpRuntimeMode } from "./AcpRuntimeMode";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

it("says under the choice where a terminal does not resume by itself", async () => {
  const host = document.createElement("div");
  const root = createRoot(host);
  const shown = async (runtime: string, value: "default" | "acp") => {
    await act(async () =>
      root.render(<AcpRuntimeMode runtime={runtime} value={value} onChange={() => {}} />),
    );
    return host.textContent?.includes("acpMode.terminalForgets");
  };
  for (const runtime of [
    "antigravity",
    "auggie",
    "copilot",
    "devin",
    "droid",
    "kimi",
    "kiro",
    "qoder",
    "vibe",
  ])
    expect(await shown(runtime, "default"), runtime).toBe(true);
  for (const runtime of ["grok", "omp", "hermes"])
    expect(await shown(runtime, "default"), runtime).toBe(false);
  expect(await shown("kimi", "acp")).toBe(false);
  await act(async () => root.unmount());
});
