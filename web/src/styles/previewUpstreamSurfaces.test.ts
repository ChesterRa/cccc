// @vitest-environment happy-dom
import { afterEach, expect, it } from "vite-plus/test";
import { readFileSync } from "node:fs";
import { fileURLToPath, URL as NodeURL } from "node:url";

// Surfaces main styled only for the pixel style: the Preview stylesheets, in the order
// preview.css imports them, must draw them too.
const read = (name: string) =>
  readFileSync(fileURLToPath(new NodeURL(`./${name}`, import.meta.url)), "utf8");
const imports = [...read("preview.css").matchAll(/@import\s+"\.\/([^"]+)"/g)].map((m) => m[1]!);
const root = document.documentElement;
const sheets: HTMLStyleElement[] = [];

afterEach(() => {
  sheets.splice(0).forEach((sheet) => sheet.remove());
  document.body.innerHTML = "";
  root.removeAttribute("data-ui-style");
  root.classList.remove("dark");
});

function render(html: string, theme: "light" | "dark" = "light") {
  root.setAttribute("data-ui-style", "preview");
  root.classList.toggle("dark", theme === "dark");
  for (const name of imports) {
    const sheet = document.createElement("style");
    sheet.textContent = read(name);
    document.head.append(sheet);
    sheets.push(sheet);
  }
  document.body.innerHTML = html;
}
const style = (selector: string) => getComputedStyle(document.querySelector(selector)!);
const value = (selector: string, property: string) =>
  style(selector).getPropertyValue(property).trim();

it("paints an initials badge on its colour's plate, light ink on light and dark ink on dark", () => {
  const badge = '<span data-avatar-badge data-avatar-badge-color="teal">AB</span>';
  render(badge);
  expect(value("[data-avatar-badge]", "background")).toBe("#1c5b5e");
  expect(value("[data-avatar-badge]", "color")).toBe("#f7f6f2");
  sheets.splice(0).forEach((sheet) => sheet.remove());
  render(badge, "dark");
  expect(value("[data-avatar-badge]", "background")).toBe("#73bdbd");
  expect(value("[data-avatar-badge]", "color")).toBe("#181715");
});

it("shows a task ID as an accent link and dims a finished task's", () => {
  render(`
    <span data-message-task>T7</span>
    <span data-message-task data-status-tone="muted">T8</span>
    <span data-composer-task data-status-tone="muted">T8</span>`);
  expect(value("[data-message-task]:not([data-status-tone])", "--preview-task")).toBe(
    value(":root", "--color-accent-primary"),
  );
  expect(style("[data-message-task]:not([data-status-tone])").fontWeight).toBe("600");
  expect(value('[data-message-task][data-status-tone="muted"]', "--preview-task")).toBe(
    value(":root", "--color-text-tertiary"),
  );
  expect(style('[data-message-task][data-status-tone="muted"]').fontWeight).toBe("500");
  // Behind the composer's own text only the tint shows.
  expect(style('[data-composer-task][data-status-tone="muted"]').color).toBe("transparent");
});

it("fades a stopped Group's name in the sidebar, less so while it is the open one", () => {
  render(`
    <div data-sidebar-group-row data-sidebar-group-status="stop" id="other">
      <span data-sidebar-group-name>a</span>
    </div>
    <div class="glass-group-item-active" data-sidebar-group-row data-sidebar-group-status="stop" id="open">
      <span data-sidebar-group-name>b</span>
    </div>
    <div data-sidebar-group-row data-sidebar-group-status="run" id="running">
      <span data-sidebar-group-name>c</span>
    </div>`);
  expect(style("#other [data-sidebar-group-name]").opacity).toBe("0.45");
  expect(style("#open [data-sidebar-group-name]").opacity).toBe("0.8");
  expect(style("#running [data-sidebar-group-name]").opacity).not.toBe("0.45");
});
