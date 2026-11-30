import { describe, expect, it } from "vite-plus/test";

import type { ResourceTab } from "../../stores/useResourcePanelStore";
import { resourceSource } from "./resourceSource";

const t = (key: string, options?: Record<string, unknown>) =>
  options ? `${key} ${JSON.stringify(options)}` : key;

function attachment(sentAt: string): ResourceTab {
  return {
    kind: "attachment",
    key: `evt:${sentAt}`,
    title: "2-report.pdf",
    messageKey: `evt:${sentAt}`,
    eventId: `evt:${sentAt}`,
    index: 0,
    blobGroupId: "g_a",
    blobPath: "state/blobs/report.pdf",
    sender: "codex-1",
    sentAt,
    media: "pdf",
    isSvg: false,
  };
}

describe("resourceSource", () => {
  it("tells apart two files of the same name one member sent within a minute", () => {
    for (const language of ["en", "zh", "ja"]) {
      const first = resourceSource(attachment("2026-12-01T06:31:03+09:00"), t, language);
      const second = resourceSource(attachment("2026-12-01T06:31:48+09:00"), t, language);
      expect(first).toContain("codex-1");
      expect(first).not.toBe(second);
    }
  });
});
