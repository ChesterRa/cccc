"""Check Chet on Claude at a loopback model, using the executable CCCC detects: its instructions, and that a
private message sent while it works does not hold back the Group message after it."""

import argparse
import http.client
import json
import os
from pathlib import Path
from queue import Empty, SimpleQueue
import socket
import sys
import tempfile
import threading
import uuid

sys.path.insert(0, str(Path(__file__).resolve().parent))
import attended_update as desktop
import managed_cli_turns as cli


# Distinct ends of ANALYST_INSTRUCTIONS. Neither appears in the test input.
FIRST = "You are Chet, CCCC's global assistant."
LAST = "explicit user instructions elsewhere retain their normal authority."


class Model(cli.Model):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        if "count_tokens" in self.path:
            return self.send_json({"input_tokens": 10})
        if not body.get("stream"):
            return self.send_json({})
        # Auxiliary requests can quote the input. Match the turn that offers Claude's own tools:
        # on a slow machine CCCC's can still be connecting, and Claude lets the model wait for them.
        own_turn = any(tool.get("name") == "Read" for tool in body.get("tools", []))
        if own_turn and self.server.marker in json.dumps(body.get("messages")):
            system = body.get("system", [])
            if isinstance(system, list):
                system = "\n".join(block.get("text", "") for block in system)
            first, last = system.find(FIRST), system.rfind(LAST)
            self.server.seen.put((first >= 0, last >= 0, 0 <= first < last))
        latest = json.dumps([m for m in body.get("messages", []) if m.get("role") == "user"][-1:])
        call = None
        if own_turn and self.server.marker + " work" in latest and "tool_result" not in latest:
            # Chet stays at work until the note waits in Claude, then uses a tool.
            # keep_listening always sets this in the end.
            self.server.working.set()
            self.server.note_waits.wait()
            call = {"file_path": str(self.server.file)}
        if own_turn and self.server.marker + " group" in latest:
            self.server.group_heard.set()
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        events = list(cli.claude_events(body["model"], "chet", call))
        if call:
            events[1]["content_block"]["name"] = "Read"
        for event in events:
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
            self.wfile.flush()


def api(host, route, method="GET", body=None):
    conn = http.client.HTTPConnection("127.0.0.1", host.port, timeout=60)
    try:
        headers = {"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{host.port}"}
        conn.request(method, "/api/v1/" + route, None if body is None else json.dumps(body), headers)
        row = json.loads(conn.getresponse().read())
        error = row.get("error") or {}
        problem = ((error.get("details") or {}).get("start_problem") or {}).get("code")
        desktop.require(row.get("ok"), f"{route}: {error.get('code')} ({problem})")
        return row["result"]
    finally:
        conn.close()


def exercise(host, provider, model, claude_config):
    runtimes = api(host, "runtimes")["runtimes"]
    # Pin Chet to the same program the catalog found, even if the host has another CLI.
    program = next(r["path"] for r in runtimes if r["name"] == "claude")
    desktop.require(program, "CCCC could not find Claude")
    print(f"CCCC selected {Path(program).name} for Chet", flush=True)
    if os.name == "nt":
        expected = Path(os.environ["RUNNER_TEMP"]) / "managed-cli/node_modules/.bin"
        desktop.require(Path(program).parent.samefile(expected), "not the pinned npm installation")
        if Path(program).suffix.lower() not in (".cmd", ".bat"):
            cli.skipped("Chet batch launch: CCCC did not select a batch file")
    route = "codex_voice/analyst-settings"
    settings = api(host, route)["settings"]
    settings.update(runtime="claude", runtime_mode="default", command=[program])
    api(host, route, "PUT", {"settings": settings, "environment_set": provider})
    try:
        api(host, "chet/start", "POST", {})
        api(host, "chet/inputs", "POST", {"id": str(uuid.uuid4()), "request": {"text": model.marker}})
        try:
            first, last, ordered = model.seen.get(timeout=cli.TURN_TIMEOUT)
        except Empty:
            raise TimeoutError("no Chet turn with this input reached the model") from None
        print(f"Chet instructions: first={first} last={last} in_order={ordered}", flush=True)
        if claude_config:
            keep_listening(host, model, claude_config)
        return Path(program).name.lower(), ordered
    finally:
        api(host, "chet/stop", "POST", {})


def note_waits(claude_config, note):
    """Whether Claude has written that this text waits in its queue."""
    for path in claude_config.glob("projects/*/*.jsonl"):
        # The last line can still be incomplete.
        for line in path.read_bytes().split(b"\n")[:-1]:
            row = json.loads(line)
            if row.get("operation") == "enqueue" and note in str(row.get("content")):
                return True
    return False


def keep_listening(host, model, claude_config):
    """Claude takes the note into the running turn. CCCC must notice, or Group messages stop."""
    def private(text):
        request = str(uuid.uuid4())
        api(host, "chet/inputs", "POST", {"id": request, "request": {"text": text}})
        return request

    def answered(request):
        rows = host.request("chet_history_list", by="user", after="0", limit=100)["records"]
        return any(row["kind"] == "result" and request in row["input_ids"]
                   and row["outcome"]["status"] == "completed" for row in rows)

    group = host.request("group_create", title="After a note", by="user")["group"]["group_id"]
    host.request("actor_add", group_id=group, actor_id="lead", runtime="custom", by="user")
    try:
        private(model.marker + " work")
        desktop.require(model.working.wait(cli.TURN_TIMEOUT), "Chet did not start the work")
        # Several lines, so that Claude records the note as pasted text.
        note = private("\n".join([model.marker + " note"] + ["One more detail."] * 30))
        desktop.wait("the note to wait in Claude", lambda: note_waits(claude_config, model.marker + " note"))
    finally:
        model.note_waits.set()
    host.request("send", group_id=group, by="lead", to=["@chet"], message_mode="send", text=model.marker + " group")
    desktop.wait("an answer to the note", lambda: answered(note), cli.TURN_TIMEOUT)
    desktop.require(model.group_heard.wait(cli.TURN_TIMEOUT), "the note holds back the next Group message")
    print("A note sent while Chet worked is answered, and Chet hears the next Group message", flush=True)


def workspace():
    # Windows can still hold a program's files briefly after it stops.
    return tempfile.TemporaryDirectory(ignore_cleanup_errors=os.name == "nt")


def check(binary, instructions_only=False):
    with workspace() as tmp, cli.ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
        # Claude trusts a folder by its full name; a Windows runner's TEMP is a short one.
        root = Path(tmp).resolve()
        work = root / "cccc_home/state/codex_voice/analyst-workdir"
        env, provider = cli.environment(root, work, "claude", f"http://127.0.0.1:{model.server_port}")
        with socket.socket() as probe:
            probe.bind(("127.0.0.1", 0))
            env.update(CCCC_WEB_HOST="127.0.0.1", CCCC_WEB_PORT=str(probe.getsockname()[1]),
                       CCCC_DAEMON_TRANSPORT="tcp", CCCC_DAEMON_HOST="127.0.0.1", CCCC_DAEMON_PORT="0")
        host = desktop.Host(binary, root, env)
        model.marker = f"Check {uuid.uuid4().hex}"
        model.seen = SimpleQueue()
        model.file = root / "status.txt"
        model.file.write_text("Nothing to report.\n", encoding="utf-8")
        model.working, model.note_waits, model.group_heard = (threading.Event() for _ in range(3))
        threading.Thread(target=model.serve_forever, daemon=True).start()
        try:
            host.start()
            return exercise(host, provider, model, None if instructions_only else Path(env["CLAUDE_CONFIG_DIR"]))
        finally:
            try:
                if host.process is not None:
                    host.stop()
            finally:
                model.shutdown()


def compare(previous, selected):
    print("Checking published CCCC", previous, flush=True)
    with workspace() as tmp:
        binary = desktop.previous_program(Path(tmp), previous)
        try:
            old, ordered = check(binary, instructions_only=True)
        except (AssertionError, OSError) as exc:
            print(f"::warning::Control INCONCLUSIVE before a clean result: {exc}")
            return
    if old != selected or not old.endswith((".cmd", ".bat")):
        print("::warning::Control INCONCLUSIVE: no matching batch entry")
    elif ordered:
        print("::warning::Control PASSED: batch problem NOT reproduced")
    else:
        print("Control FAILED: missing or reordered Chet instructions")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--compare", choices=["0.4.90"])
    args = parser.parse_args()
    if sys.platform == "linux":
        if os.geteuid() == 0 or [name for _, name in socket.if_nameindex()] != ["lo"]:
            parser.error("run unprivileged in a loopback-only namespace")
    elif not (os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
              and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"):
        parser.error("requires a GitHub-hosted Windows runner")
    print("Checking candidate", flush=True)
    selected, ordered = check(args.binary.resolve(strict=True))
    desktop.require(ordered, "Claude did not receive both ends of Chet's instructions")
    if args.compare:
        compare(args.compare, selected)


if __name__ == "__main__":
    main()
