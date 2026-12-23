// Presses paste, copy and interrupt keys in both kinds of CCCC terminal with an
// installed browser, and checks what the page sends. Uses only temporary homes.
// Usage: node terminal_keys.mjs CCCC_BINARY BROWSER_CHANNEL, with playwright-core on NODE_PATH.
import { spawn, spawnSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const { chromium } = createRequire(import.meta.url)("playwright-core");
const [binary, channel] = [resolve(process.argv[2]), process.argv[3]];
const root = mkdtempSync(join(tmpdir(), "cccc-terminal-keys-"));
const keep = [
  "PATH",
  "SystemRoot",
  "SystemDrive",
  "ComSpec",
  "PATHEXT",
  "ProgramFiles",
  "PROGRAMDATA",
  "WINDIR",
];
const env = Object.fromEntries(
  keep.filter((key) => process.env[key]).map((key) => [key, process.env[key]]),
);
const folder = (...parts) => {
  const path = join(root, ...parts);
  mkdirSync(path, { recursive: true });
  return path;
};
const home = folder("home");
Object.assign(env, {
  HOME: home,
  USERPROFILE: home,
  CCCC_HOME: folder("cccc"),
  TEMP: folder("temp"),
  TMP: folder("temp"),
  TMPDIR: folder("temp"),
  APPDATA: folder("home", "AppData", "Roaming"),
  LOCALAPPDATA: folder("home", "AppData", "Local"),
  LANG: "en_US.UTF-8",
  TERM: "xterm-256color",
  CCCC_DAEMON_TRANSPORT: "tcp",
  CCCC_DAEMON_HOST: "127.0.0.1",
  CCCC_DAEMON_PORT: "0",
});
if (process.platform !== "win32") env.SHELL = "/bin/bash";
const work = folder("work");
const port = await new Promise((done) => {
  const probe = createServer().listen(0, "127.0.0.1", () => {
    const { port: free } = probe.address();
    probe.close(() => done(free));
  });
});
const origin = `http://127.0.0.1:${port}`;
const cccc = (...args) => {
  const run = spawnSync(binary, args, { env, cwd: work, encoding: "utf8", timeout: 90_000 });
  if (run.status !== 0)
    throw new Error(`cccc ${args.slice(0, 2).join(" ")} exited with ${run.status}`);
  return run.stdout;
};
const until = async (label, read, limit = 60_000) => {
  for (const end = Date.now() + limit; ; await new Promise((next) => setTimeout(next, 100))) {
    const value = await read();
    if (value) return value;
    if (Date.now() > end) throw new Error(`Timed out: ${label}`);
  }
};

const failures = [];
const check = (label, passed) => {
  console.log(`${passed ? "ok  " : "FAIL"} ${label}`);
  if (!passed) failures.push(label);
};

async function keys(page, clipboard, name, area, screen, sent) {
  const input = (from) =>
    Buffer.from(
      sent
        .slice(from)
        .filter((f) => f[0] === "0")
        .map((f) => f.slice(1))
        .join(""),
      "latin1",
    ).toString("utf8");
  const settle = () => page.waitForTimeout(600);
  const word = () => `W${Math.random().toString(36).slice(2, 10)}`;
  const press = async (chord) => {
    const from = sent.length;
    await area.focus();
    await page.keyboard.press(chord);
    await settle();
    return input(from);
  };
  const echoed = async (limit = 15_000) => {
    const text = word();
    await area.focus();
    await page.keyboard.type(`echo ${text}`);
    await page.keyboard.press("Enter");
    const row = await until(
      `${name}: the shell answers`,
      () =>
        screen.evaluate((el, wanted) => {
          const line = [...el.querySelectorAll(".xterm-rows > div")].find(
            (node) => node.textContent.trim() === wanted,
          );
          const box = line?.getBoundingClientRect();
          return box && { x: box.x + 15, y: box.y + box.height / 2 };
        }, text),
      limit,
    );
    return { text, row };
  };
  const select = async () => {
    const { text, row } = await echoed();
    await page.mouse.dblclick(row.x, row.y);
    await settle();
    return text;
  };

  // Keys typed before the shell answers are lost, so wait for its prompt and one full round trip.
  await until(`${name}: the shell prompt`, () =>
    screen.evaluate((el) =>
      [...el.querySelectorAll(".xterm-rows > div")].some((node) => node.textContent.trim()),
    ),
  );
  await echoed(60_000);

  for (const order of [
    ["v", "Control"],
    ["Control", "v"],
  ]) {
    const text = word();
    await clipboard.write(text);
    const from = sent.length;
    await area.focus();
    await page.keyboard.down("Control");
    await page.keyboard.down("v");
    await page.waitForTimeout(60);
    for (const key of order) await page.keyboard.up(key);
    await settle();
    const got = input(from);
    check(
      `${name}: Ctrl+V pastes once, ${order[0]} released first`,
      got.split(text).length === 2 && !got.includes("\x16"),
    );
    await press("Control+c");
  }
  const copied = await select();
  await clipboard.write("before");
  check(
    `${name}: Ctrl+C with a selection copies and does not interrupt`,
    (await press("Control+c")) === "" && (await clipboard.read()) === copied,
  );
  check(`${name}: the next Ctrl+C interrupts`, (await press("Control+c")) === "\x03");
  const kept = await select();
  await clipboard.write("before");
  check(
    `${name}: Ctrl+Shift+C copies and does not interrupt`,
    (await press("Control+Shift+C")) === "" && (await clipboard.read()) === kept,
  );
}

Object.assign(env, { CCCC_WEB_HOST: "127.0.0.1", CCCC_WEB_PORT: String(port) });
const web = spawn(binary, ["--headless"], { env, cwd: work, stdio: "ignore" });
const exited = () => web.exitCode !== null || web.signalCode !== null;
const stop = async () => {
  try {
    const { receipt } = JSON.parse(cccc("daemon", "stop"));
    if (receipt.unconfirmed.length || receipt.unconfirmed_group_terminals.length)
      throw new Error("CCCC could not confirm that everything stopped");
    await until("CCCC exits", exited, 40_000);
    if (web.exitCode !== 0) throw new Error("CCCC did not exit cleanly");
  } finally {
    if (!exited()) web.kill();
  }
};
let browser;
try {
  await until("CCCC Web", () =>
    fetch(`${origin}/api/v1/ping`).then(
      (reply) => reply.ok,
      () => false,
    ),
  );
  const group = cccc("group", "create", "--port", String(port), "--title", "keys").match(
    /g_[a-f0-9]{8,}/,
  )[0];
  cccc("attach", "--group", group, "--port", String(port), work);
  const shell =
    process.platform === "win32" ? "cmd.exe /d /q /k prompt $G" : "/bin/bash --noprofile --norc -i";
  cccc(
    "actor",
    "add",
    "guest",
    "--group",
    group,
    "--port",
    String(port),
    "--runtime",
    "custom",
    "--command",
    shell,
    "--submit",
    "none",
  );
  cccc("actor", "start", "guest", "--group", group, "--port", String(port));

  browser = await chromium.launch({ channel, headless: true });
  console.log(`${channel} ${browser.version()}`);
  // A separate page owns clipboard access: the page under test keeps the browser's default refusal.
  const helper = await browser.newContext();
  await helper.grantPermissions(["clipboard-read", "clipboard-write"], { origin });
  const clip = await helper.newPage();
  await clip.goto(`${origin}/api/v1/ping`);
  const page = await (
    await browser.newContext({
      viewport: { width: 1440, height: 960 },
      locale: "en-US",
      serviceWorkers: "block",
    })
  ).newPage();
  page.setDefaultTimeout(20_000);
  const across = async (work) => {
    await clip.bringToFront();
    const value = await work();
    await page.bringToFront();
    return value;
  };
  const clipboard = {
    write: (text) =>
      across(() => clip.evaluate((value) => navigator.clipboard.writeText(value), text)),
    read: () => across(() => clip.evaluate(() => navigator.clipboard.readText())),
  };
  const sent = [];
  page.on("websocket", (socket) =>
    socket.on("framesent", ({ payload }) =>
      sent.push(typeof payload === "string" ? payload : payload.toString("latin1")),
    ),
  );
  await page.goto(`${origin}/ui/?group=${group}`, { waitUntil: "domcontentloaded" });
  await page.locator("[data-group-view-switch]:visible button").last().click();

  const member = page.locator(".xterm:not([data-group-terminal-pane] .xterm)").first();
  await member.locator(".xterm-helper-textarea").waitFor({ state: "attached" });
  await keys(
    page,
    clipboard,
    "member terminal",
    member.locator(".xterm-helper-textarea"),
    member,
    sent,
  );

  const pane = page.locator("[data-group-terminal-pane]:visible").first();
  if (!(await pane.isVisible()))
    await page.locator("[data-group-terminal-key]:visible").first().click();
  await pane.locator("[data-group-terminal-open]").click();
  await pane.locator("[data-group-terminal-close]").waitFor();
  await keys(
    page,
    clipboard,
    "Group terminal",
    pane.locator(".xterm-helper-textarea").first(),
    pane.locator(".xterm").first(),
    sent,
  );
} catch (error) {
  failures.push(error.message);
  console.error(error);
} finally {
  try {
    await browser?.close();
  } finally {
    await stop();
  }
}
if (failures.length)
  throw new Error(`${failures.length} terminal key checks failed; files kept in ${root}`);
rmSync(root, { recursive: true, force: true, maxRetries: 10, retryDelay: 500 });
console.log("Terminal key checks passed");
