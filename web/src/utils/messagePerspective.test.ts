import { describe, expect, it } from "vite-plus/test";
import {
  appendQuotedOriginalPerspective,
  forwardedMessageText,
  getMessageInsight,
} from "./messagePerspective";

describe("message perspective projection", () => {
  it("normalizes only a string insight", () => {
    expect(getMessageInsight({ insight: "  provisional view  " })).toBe("provisional view");
    expect(getMessageInsight({ insight: 42 })).toBe("");
    expect(getMessageInsight(null)).toBe("");
  });

  it("quotes inherited perspective during a manual relay instead of creating a new claim", () => {
    expect(
      appendQuotedOriginalPerspective("Relay note\n\nMain body", "Original view", "peer1"),
    ).toBe(
      "Relay note\n\nMain body\n\nOriginal sender perspective (quoted from peer1):\nOriginal view",
    );
  });

  it("names the original's author below the forwarding note", () => {
    const source = { by: "dev", data: { text: " First line\nSecond line ", insight: "A risk" } };
    expect(forwardedMessageText(" Please check ", source)).toBe(
      "Please check\n\nOriginal message (from dev):\nFirst line\nSecond line\n\n" +
        "Original sender perspective (quoted from dev):\nA risk",
    );
    expect(forwardedMessageText("", { by: "user", data: { text: "Only this" } })).toBe(
      "Original message (from user):\nOnly this",
    );
  });

  it("tells apart authors who write from the same connected instance", () => {
    const from = (member: string) =>
      forwardedMessageText("", {
        by: "connect:i-far",
        data: { text: "Done", src_instance_id: "i-far", source_user_id: member },
      });
    expect(from("dev")).toBe("Original message (from connect:i-far/dev):\nDone");
    expect(from("reviewer")).toBe("Original message (from connect:i-far/reviewer):\nDone");
  });

  it("does not announce an original that has no text", () => {
    expect(forwardedMessageText("Look at the file", { by: "dev", data: { text: " " } })).toBe(
      "Look at the file",
    );
    expect(forwardedMessageText("", { by: "dev", data: {} })).toBe("");
  });
});
