r"""Check Web's local restart with a busy managed member, even for two builds of one version.

On Linux, use bubblewrap, Google Chrome and the chosen CLI on PATH. Use the Python
interpreter that has Playwright installed (.venv/bin/python in this example).
Run from the checkout with two trusted standalone executables outside /tmp.
Repeat with --runtime claude to check Claude Code.

    bwrap --unshare-all --die-with-parent --ro-bind / / --dev /dev --proc /proc \
        --tmpfs /tmp --tmpfs /run --setenv TMPDIR /tmp \
        .venv/bin/python -IBu scripts/tests/web_keep_agents.py /path/to/previous/cccc target/release/cccc --runtime codex

Only temporary copies are installed. The real CLI talks to a loopback model.
"""

import argparse
from http.server import ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import socket
import sys
import tempfile
import threading

from playwright.sync_api import expect, sync_playwright

sys.path.insert(0, str(Path(__file__).resolve().parent))
from attended_update import Host, digest, require, wait
import managed_cli_turns as cli


DRAFT = "Keep this draft.\nDo not send it."


def member(host, group):
    (actor,) = host.request("actor_list", group_id=group)["actors"]
    pid = actor["pid"]
    require(actor["running"] and pid, "member has no live process")
    # Field 22 is the start time in ticks. The process name can contain spaces.
    return pid, Path(f"/proc/{pid}/stat").read_text().rsplit(")", 1)[1].split()[19]


def restart(page, host, group, candidate, expected):
    before = member(host, group)
    page.locator("[data-app-settings-trigger]").first.click()
    page.locator("[data-app-settings-open-all]").first.click()
    page.get_by_text("This instance", exact=True).first.click()
    page.get_by_text("Update", exact=True).first.click()
    # Replace the file, leaving the running executable on its original inode.
    staged = host.binary.with_name("candidate")
    shutil.copy2(candidate, staged)
    staged.replace(host.binary)
    page.get_by_role("button", name="Restart CCCC", exact=True).click()
    with page.expect_response(lambda r: r.url.endswith("/api/v1/update/start") and r.request.method == "POST") as sent:
        page.get_by_role("button", name="Keep agents and Group terminals running", exact=True).click()
    response = sent.value
    body = response.request.post_data_json
    require(body["source"] == "local" and body["mode"] == "keep", "wrong update request")
    start = response.json()["result"]
    require(start["accepted"] and start["transaction"], "restart not accepted")

    def observed():
        last = host.web("status")["status"].get("last")
        if last and last["transaction"] == start["transaction"]:
            require(last["source"] == "local" and last["result"] == "restarted", "local restart failed")
            if last["agents"]["state"] != "observing":
                return last["agents"]

    result = wait("member observation on the original Web port", observed)
    require(result["state"] == "observed", "member observation failed")
    for key in ("reattached", "restarted", "not_back", "unconfirmed"):
        found = [(item["group_id"], item["actor_id"]) for item in result[key]]
        require(found == ([(group, cli.ACTOR)] if key == "reattached" else []), f"wrong list: {key}")
    pid = host.request("ping")["pid"]
    require(digest(Path(f"/proc/{pid}/exe")) == expected, "daemon did not switch to the candidate")
    require(member(host, group) == before, "member process changed")
    print(f"New daemon {pid}, original member {before[0]} still working. Releasing reply.")


def exercise(page, host, runtime, provider, model, candidate):
    old, new = digest(host.binary), digest(candidate)
    require(old != new, "pass two different builds")
    print(f"{runtime}: {old} -> {new}")
    started = host.start()
    require(digest(Path(f"/proc/{started['pid']}/exe")) == old, "unexpected initial daemon")
    group = host.group()
    host.request("actor_add", group_id=group, by="user", actor_id=cli.ACTOR, runtime=runtime, env=provider)
    host.request("group_start", group_id=group, by="user")
    turns = []
    cli.check_turn(host.home, group, model, turns, 1)
    page.goto(f"http://127.0.0.1:{host.port}/ui/")
    page.get_by_text(turns[0].text, exact=True).first.wait_for()
    composer = page.get_by_role("textbox", name="Message input")
    composer.fill(DRAFT)
    cli.check_turn(host.home, group, model, turns, 2, lambda: restart(page, host, group, candidate, new))
    page.keyboard.press("Escape")
    expect(composer).to_have_value(DRAFT)
    page.reload(wait_until="domcontentloaded")
    expect(composer).to_have_value(DRAFT)
    for turn in turns:
        page.get_by_text(turn.text, exact=True).first.wait_for()
    cli.check_turn(host.home, group, model, turns, 3)
    page.get_by_text(turns[-1].text, exact=True).first.wait_for()
    expect(composer).to_have_value(DRAFT)
    rows = host.request("ledger_search", group_id=group, limit=200)["events"]
    messages = [e for e in rows if e["kind"] == "chat.message"]
    require(len(messages) == 6, "unexpected messages, check that the draft was not sent")
    require([e["id"] for e in messages if e["by"] == "user"] == [t.source for t in turns], "user history changed")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("previous", type=Path)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("--runtime", choices=("codex", "claude"), required=True)
    args = parser.parse_args()
    if sys.platform != "linux" or os.geteuid() == 0 or [name for _, name in socket.if_nameindex()] != ["lo"]:
        parser.error("run unprivileged in a Linux network namespace with only loopback")
    if not shutil.which(args.runtime):
        parser.error(f"{args.runtime} not found on PATH")
    cli.TURN_TIMEOUT = 120
    with tempfile.TemporaryDirectory(dir="/tmp") as temp, ThreadingHTTPServer(("127.0.0.1", 0), cli.Model) as model:
        root = Path(temp)
        work = root / "project"
        work.mkdir()
        env, provider = cli.environment(root, work, args.runtime, f"http://127.0.0.1:{model.server_port}")
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            env.update(
                CCCC_WEB_HOST="127.0.0.1", CCCC_WEB_PORT=str(probe.getsockname()[1]),
                CCCC_DAEMON_TRANSPORT="tcp", CCCC_DAEMON_HOST="127.0.0.1", CCCC_DAEMON_PORT="0",
            )
        binary = root / "bin/cccc"
        binary.parent.mkdir()
        shutil.copy2(args.previous, binary)
        (binary.parent / ".cccc-standalone").write_text("standalone-v1\n")
        env["PATH"] = str(binary.parent) + os.pathsep + env["PATH"]
        host = Host(binary, work, env)
        model.turn = None
        threading.Thread(target=model.serve_forever, daemon=True).start()
        try:
            with sync_playwright() as pw:
                browser = pw.chromium.launch(channel="chrome", headless=True, env=env)
                page = browser.new_page(locale="en-US")
                exercise(page, host, args.runtime, provider, model, args.candidate)
                browser.close()
        finally:
            if model.turn:
                model.turn.working.set()
            model.shutdown()
            if host.process and host.process.poll() is None:
                host.stop()
    print("PASS: three linked replies, one per request, with history and unsent draft after reload.")


if __name__ == "__main__":
    main()
