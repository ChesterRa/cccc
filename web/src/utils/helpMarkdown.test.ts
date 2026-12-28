import { describe, expect, it } from "vite-plus/test";

import {
  buildHelpMarkdown,
  hasSectionBreak,
  parseHelpMarkdown,
  updateActorHelpNote,
} from "./helpMarkdown";

describe("scoped help blocks", () => {
  it("flags only lines that the parser reads as level-2 headings", () => {
    expect(hasSectionBreak("Check first.\n## Next steps\nReport back.")).toBe(true);
    expect(hasSectionBreak("Check first.\r\n## Next steps")).toBe(true);
    expect(hasSectionBreak("a\r## end\rb")).toBe(true);
    expect(hasSectionBreak("## @actor: other")).toBe(true);
    expect(hasSectionBreak("## A\u2028B")).toBe(true);
    expect(hasSectionBreak("##\u0085title")).toBe(true);
    expect(hasSectionBreak("##\uFEFFtitle")).toBe(false);
    for (const kept of [
      "### Next steps",
      " ## indented sample",
      "##no-space",
      "Mentions ## mid-line",
    ]) {
      expect(hasSectionBreak(kept), kept).toBe(false);
    }
  });

  it("keeps every block of a repeated tag when another agent's notes change", () => {
    const markdown = [
      "## @role: peer\n\nFirst for peers.",
      "## @actor: writer\n\nWrite short.",
      "## @role: peer\n\nAdded for peers.",
      "## @actor: writer\n\nAsk first.",
    ].join("\n\n");
    const rebuilt = updateActorHelpNote(markdown, "reviewer", "Only read.");
    const parsed = parseHelpMarkdown(rebuilt);
    expect(parsed.peer).toBe("First for peers.\n\nAdded for peers.");
    expect(parsed.actorNotes.writer).toBe("Write short.\n\nAsk first.");
    expect(parsed.actorNotes.reviewer).toBe("Only read.");
    expect(rebuilt.match(/## @role: peer/g)).toHaveLength(1);
  });

  it("keeps a repeated block that starts with a heading on its tag line with its agent", () => {
    const markdown = "## @actor: writer\n\nFirst.\n\n## @actor: writer ## Sample\nWriter only.\n";
    const rebuilt = updateActorHelpNote(markdown, "reviewer", "Only read.");
    const parsed = parseHelpMarkdown(rebuilt);
    expect(parsed.common).toBe("");
    expect(parsed.actorNotes.writer).toBe("First.\n\n ## Sample\nWriter only.");
    expect(updateActorHelpNote(rebuilt, "reviewer", "Only read.")).toBe(rebuilt);
  });

  it("treats an agent ID that is also a property name like any other", () => {
    const order = ["constructor", "reviewer"];
    const untouched = updateActorHelpNote("Shared.\n", "reviewer", "Only read.", order);
    expect(untouched).toBe("Shared.\n\n## @actor: reviewer\n\nOnly read.\n");
    const given = updateActorHelpNote(untouched, "constructor", "Build it.", order);
    expect(parseHelpMarkdown(given).actorNotes.constructor).toBe("Build it.");
    expect(updateActorHelpNote(given, "constructor", "", order)).toBe(untouched);
  });

  it("keeps an indented heading line inside its block when the file is rebuilt", () => {
    const markdown =
      "## @actor: writer\n\n  ## literal sample\nkept\n\n## @role: peer\n\n ## peer sample\n";
    const parsed = parseHelpMarkdown(markdown);
    expect(parsed.actorNotes.writer).toBe("  ## literal sample\nkept");
    expect(parsed.peer).toBe(" ## peer sample");

    const rebuilt = updateActorHelpNote(markdown, "lead", "Lead note.");
    const reparsed = parseHelpMarkdown(rebuilt);
    expect(reparsed.actorNotes.writer).toBe("  ## literal sample\nkept");
    expect(reparsed.peer).toBe(" ## peer sample");
    expect(reparsed.actorNotes.lead).toBe("Lead note.");
    expect(reparsed.common).toBe("");
  });

  it("keeps a legacy note written on its tag line in that form", () => {
    const markdown = "## @actor: writer ## inline start\nsecond line\n";
    expect(parseHelpMarkdown(markdown).actorNotes.writer).toBe("## inline start\nsecond line");
    const rebuilt = updateActorHelpNote(markdown, "lead", "Lead note.");
    expect(rebuilt).toContain("## @actor: writer ## inline start\nsecond line");
    const reparsed = parseHelpMarkdown(rebuilt);
    expect(reparsed.actorNotes.writer).toBe("## inline start\nsecond line");
    expect(reparsed.common).toBe("");
  });

  it("keeps blank lines inside a member note, as the daemon does", () => {
    const markdown = "## @actor: writer\n\nFirst paragraph.\n\nSecond paragraph.\n";
    const parsed = parseHelpMarkdown(markdown);
    expect(parsed.actorNotes.writer).toBe("First paragraph.\n\nSecond paragraph.");
    expect(buildHelpMarkdown({ ...parsed, actorOrder: ["writer"] })).toBe(markdown);
  });
});
