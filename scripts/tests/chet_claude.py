"""Check Chet's Claude instructions at a loopback model, using the executable CCCC detects."""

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
        # Auxiliary requests can quote the input. Match the turn that offers CCCC tools.
        if self.server.marker in json.dumps(body.get("messages")) and cli.offers_cccc(body.get("tools", [])):
            system = body.get("system", [])
            if isinstance(system, list):
                system = "\n".join(block.get("text", "") for block in system)
            first, last = system.find(FIRST), system.rfind(LAST)
            self.server.seen.put((first >= 0, last >= 0, 0 <= first < last))
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for event in cli.claude_events(body["model"], "chet", None):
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


def exercise(host, provider, model):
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
            raise TimeoutError("no Chet turn with this input and CCCC tools reached the model") from None
        print(f"Chet instructions: first={first} last={last} in_order={ordered}", flush=True)
        return Path(program).name.lower(), ordered
    finally:
        api(host, "chet/stop", "POST", {})


def workspace():
    # Windows can still hold a program's files briefly after it stops.
    return tempfile.TemporaryDirectory(ignore_cleanup_errors=os.name == "nt")


def check(binary):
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
        threading.Thread(target=model.serve_forever, daemon=True).start()
        try:
            host.start()
            return exercise(host, provider, model)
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
            old, ordered = check(binary)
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
