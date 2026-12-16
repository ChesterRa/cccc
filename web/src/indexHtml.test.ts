// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { fileURLToPath, URL as NodeURL } from "node:url";
import { describe, expect, it } from "vite-plus/test";

describe("index.html", () => {
  it("keeps a hidden element right after #root so <body> changes leave #root's :last-child alone", () => {
    const html = readFileSync(fileURLToPath(new NodeURL("../index.html", import.meta.url)), "utf8");
    const page = new DOMParser().parseFromString(html, "text/html");
    const next = page.getElementById("root")?.nextElementSibling;
    expect(next?.tagName).toBe("DIV");
    expect(next?.hasAttribute("hidden")).toBe(true);
  });
});
