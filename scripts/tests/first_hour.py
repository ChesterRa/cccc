"""Walk a newcomer's first steps in the Web UI with a real browser and save a picture of each.

The person has one agent CLI, opens CCCC from a terminal of their own, and works in an
older project whose folder name has a space and Chinese characters. CCCC and the CLI are
taken from PATH as they are; nothing here adds to it. The model is a stand-in on this
computer, so no account or credit is used.

Run it only in a disposable home, such as a GitHub-hosted runner:
  python first_hour.py --agent claude|codex --browser msedge|webkit|chrome --out DIR
"""

import argparse
import json
import re
import shutil
import subprocess
import sys
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path

from playwright.sync_api import sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parent))
import managed_cli_turns as cli

ANSWER = "The start command in the README has changed. The rest is fine."
FOLDER = "我的 网店"
ADDRESS = "http://127.0.0.1:8848"
NAMES = {"claude": "Claude Code", "codex": "Codex"}


class Model(cli.Model):
    """Answer each message from the user once, through CCCC's reply tool."""

    agent = "claude"
    answered: set[str] = set()

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        if "count_tokens" in self.path:
            return self.send_json({"input_tokens": 10})
        if not body.get("stream"):
            return self.send_json({})
        args = None
        if cli.offers_reply(body.get("tools", []), self.agent):
            text = json.dumps(body["input" if self.agent == "codex" else "messages"], ensure_ascii=False)
            group = re.findall(r"group_id[=:]\s*[\\\"]*(g_[0-9a-f]+)", text)
            waiting = [
                e for e in re.findall(r"user → [^\[]{0,80}\[event_id=([0-9a-f]{32})", text) if e not in self.answered
            ]
            if group and waiting:
                self.answered.add(waiting[-1])
                args = dict(group_id=group[-1], event_id=waiting[-1], to=["user"], mode="send", text=ANSWER)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        events = cli.codex_events if self.agent == "codex" else cli.claude_events
        for event in events(body["model"], f"call_{time.monotonic_ns()}", args):
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
            self.wfile.flush()


def prepare(home, agent, endpoint):
    """A CLI that has been used before, and an older project of this person's."""
    project = home / FOLDER
    project.mkdir()
    (project / "README.md").write_text("# Shop\n\nStart it with `npm start`.\n", encoding="utf-8")
    subprocess.run(["git", "init", "-q", str(project)], check=True)
    if agent == "codex":
        (home / ".codex").mkdir(exist_ok=True)
        config = f"""model_provider = "mock"
model = "gpt-5"
[model_providers.mock]
name = "local-fixture"
base_url = "{endpoint}/v1"
wire_api = "responses"
[projects.{json.dumps(str(project), ensure_ascii=False)}]
trust_level = "trusted"
"""
        (home / ".codex" / "config.toml").write_text(config, encoding="utf-8")
        return
    trusted = {key: {"hasTrustDialogAccepted": True} for key in (str(project), project.as_posix())}
    used = dict(hasCompletedOnboarding=True, projects=trusted)
    (home / ".claude.json").write_text(json.dumps(used), encoding="utf-8")
    (home / ".claude").mkdir(exist_ok=True)
    env = dict(
        ANTHROPIC_BASE_URL=endpoint,
        ANTHROPIC_AUTH_TOKEN=cli.MOCK_TOKEN,
        ENABLE_TOOL_SEARCH="false",
        DISABLE_AUTOUPDATER="1",
    )
    (home / ".claude" / "settings.json").write_text(json.dumps({"env": env}), encoding="utf-8")


class Walk:
    def __init__(self, page, out):
        self.page, self.out, self.start, self.count = page, out, time.monotonic(), 0

    def step(self, what, act=None, until=None, limit=20):
        """Do one thing as the person would, wait for what they should then see, keep a picture."""
        self.count += 1
        began = time.monotonic()
        try:
            if act:
                act()
            if until:
                until.first.wait_for(state="visible", timeout=limit * 1000)
            result = "ok"
        except Exception as error:
            result = "FAILED " + str(error).split("\n")[0][:160]
        self.page.wait_for_timeout(700)
        self.page.screenshot(path=str(self.out / f"{self.count:02d}-{re.sub(r'[^a-z0-9]+', '-', what.lower())}.png"))
        print(
            f"{time.monotonic() - self.start:6.1f}s  {time.monotonic() - began:5.1f}s  {result:8s}  {what}", flush=True
        )
        if result != "ok":
            print(
                "The page says:", re.sub(r"\s*\n\s*", " | ", self.page.locator("body").inner_text())[:1500], flush=True
            )
            raise SystemExit(1)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--agent", choices=NAMES, default="claude")
    parser.add_argument("--browser", choices=("msedge", "webkit", "chrome"), required=True)
    parser.add_argument("--out", type=Path, required=True)
    options = parser.parse_args()
    # A Windows runner's pipe is not UTF-8, and the page's text may be Chinese.
    sys.stdout.reconfigure(encoding="utf-8")
    options.out.mkdir(parents=True, exist_ok=True)
    home = Path.home()
    if any((home / name).exists() for name in (".cccc", ".claude", ".claude.json", ".codex")):
        raise SystemExit("This home is in use. Run the walk in a disposable one.")
    for name in ("cccc", options.agent):
        print(f"{name}: {'found' if shutil.which(name) else 'NOT FOUND'} on PATH", flush=True)
    with ThreadingHTTPServer(("127.0.0.1", 0), Model) as model, sync_playwright() as play:
        threading.Thread(target=model.serve_forever, daemon=True).start()
        Model.agent = options.agent
        prepare(home, options.agent, f"http://127.0.0.1:{model.server_port}")
        program = subprocess.Popen([shutil.which("cccc") or "cccc"], cwd=home / FOLDER, stdin=subprocess.DEVNULL)
        engine = play.webkit if options.browser == "webkit" else play.chromium
        browser = engine.launch(**({} if options.browser == "webkit" else {"channel": options.browser}))
        page = browser.new_page(viewport=dict(width=1366, height=768), locale="en-US")
        faults = []
        page.on("pageerror", lambda error: faults.append(str(error)[:200]))
        button = lambda name: page.get_by_role("button", name=name).filter(visible=True).first
        first = button(re.compile("^Create Your First Group$", re.I))
        walk = Walk(page, options.out)
        try:
            for _ in range(60):
                try:
                    page.goto(ADDRESS + "/ui/", timeout=5000)
                    break
                except Exception:
                    time.sleep(1)
            walk.step("The first page", until=first, limit=40)
            walk.step("Create a Group", lambda: first.click(), button("Browse"))
            walk.step("Browse", lambda: button("Browse").click(), button(FOLDER))
            walk.step("Choose the project", lambda: button(FOLDER).click())
            walk.step("Create", lambda: button(re.compile("^Create Group$")).click(), page.locator("[data-quick-add]"))
            offer = page.locator("[data-quick-add]")
            name = NAMES[options.agent]
            press = lambda: offer.get_by_role("button", name=re.compile(name)).first.click()
            walk.step(f"Press {name}", press, offer.get_by_text(re.compile("^Add another")), 60)
            if options.agent == "claude":
                # It warns about Bypass Permissions mode the first time, with "No, exit" selected.
                asked = page.locator("[data-chat-column]").get_by_role("button", name=re.compile("your confirmation"))
                rows = page.locator(".xterm-rows").filter(has_text="Yes, I accept")
                tab = page.get_by_text("Messages", exact=True).filter(visible=True)
                walk.step("It asks for a confirmation", until=asked, limit=60)
                walk.step("Open its terminal", lambda: asked.first.click(), rows)
                walk.step("Choose Yes, I accept", lambda: page.keyboard.press("ArrowDown"))
                walk.step("Confirm", lambda: page.keyboard.press("Enter"))
                walk.step("Back to the messages", lambda: tab.first.click(), offer)
            walk.step(f"Press {name} again", press, button(re.compile("^Check each other")), 60)
            walk.step("Choose Check each other", button(re.compile("^Check each other")).click)
            draft = page.locator("[data-message-id]").get_by_text("@foreman")
            walk.step("Send the draft", lambda: button(re.compile("^Send message")).click(), draft)
            walk.step("The answer", until=page.locator("[data-message-id]").get_by_text(ANSWER), limit=120)
        finally:
            print("Page errors:", faults or "none", flush=True)
            browser.close()
            subprocess.run([shutil.which("cccc") or "cccc", "daemon", "stop"], stdin=subprocess.DEVNULL, timeout=60)
            program.terminate()
            program.wait(30)
            model.shutdown()


if __name__ == "__main__":
    main()
