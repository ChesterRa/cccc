import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vite-plus/test";

import { HeadlessRawTrace } from "./HeadlessRawTrace";

vi.mock("react-i18next", async () => {
  const table = (await import("../../i18n/locales/en/actors.json")).default as unknown as Record<
    string,
    string
  >;
  const t = (key: string, options?: { count?: number; defaultValue?: string }) => {
    const plural =
      options?.count === undefined
        ? undefined
        : table[`${key}_${options.count === 1 ? "one" : "other"}`];
    return (plural ?? table[key] ?? options?.defaultValue ?? key).replace(
      "{{count}}",
      String(options?.count ?? ""),
    );
  };
  return { useTranslation: () => ({ t, i18n: { language: "en" } }) };
});

describe("HeadlessRawTrace lifecycle status", () => {
  it.each([
    ["headless.turn.started", "active", true],
    ["headless.turn.cancelled", "inactive", false],
    ["headless.control.queued", "attention", false],
    ["headless.control.stalled", "attention", false],
    ["headless.turn.completed", "neutral", false],
  ] as const)("renders %s without a misleading running label", (type, dot, running) => {
    const html = renderToStaticMarkup(
      <HeadlessRawTrace
        events={[{ type, actor_id: "coder", data: { turn_id: "turn-1" } }]}
        emptyLabel="empty"
        isDark={false}
      />,
    );

    expect(html).toContain(`data-status-dot="${dot}"`);
    expect(html.includes(">running<")).toBe(running);
  });

  it("names a paused sign-in by its status, not as an exited session", () => {
    const html = renderToStaticMarkup(
      <HeadlessRawTrace
        events={[
          {
            type: "headless.session.exited",
            actor_id: "qoder",
            data: { reason: "qoder_login_required" },
          },
        ]}
        emptyLabel="empty"
        isDark={false}
      />,
    );

    expect(html).toContain("Sign in to Qoder");
    expect(html).toContain("reason: qoder_login_required");
    expect(html).not.toContain("session exited");
  });
});
