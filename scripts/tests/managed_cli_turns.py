"""Exercise the installed Claude Code and Codex CLIs against a loopback model.

Run as a non-root user in an isolated Linux network namespace with only lo.
Each CLI gets an empty project, a new daemon, and private provider state.
"""

import argparse
import json
import os
import socket
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


FAILURE = "offline model refused this turn"
ACTOR = "worker"
TOOL = "cccc_message_reply"
TURN_TIMEOUT = 30


def offers_reply(tools, claude):
    if claude:
        return any(entry.get("name") == "mcp__cccc__" + TOOL for entry in tools)
    return any(
        entry.get("name") == "mcp__cccc" and any(tool.get("name") == TOOL for tool in entry.get("tools", []))
        for entry in tools
    )


def claude_events(model, call_id, args):
    message = dict(
        id="msg_" + call_id,
        type="message",
        role="assistant",
        model=model,
        content=[],
        stop_reason=None,
        stop_sequence=None,
        usage=dict(input_tokens=10, output_tokens=0),
    )
    yield dict(type="message_start", message=message)
    if args:
        block = dict(type="tool_use", name="mcp__cccc__" + TOOL, id=call_id, input={})
        delta = dict(type="input_json_delta", partial_json=json.dumps(args))
    else:
        block = dict(type="text", text="")
        delta = dict(type="text_delta", text="Finished")
    yield dict(type="content_block_start", index=0, content_block=block)
    yield dict(type="content_block_delta", index=0, delta=delta)
    yield dict(type="content_block_stop", index=0)
    yield dict(
        type="message_delta",
        delta=dict(stop_reason="tool_use" if args else "end_turn", stop_sequence=None),
        usage=dict(output_tokens=8),
    )
    yield dict(type="message_stop")


def codex_events(model, call_id, args):
    response = dict(
        id="resp_" + call_id,
        object="response",
        created_at=int(time.time()),
        status="in_progress",
        model=model,
        output=[],
    )
    yield dict(type="response.created", response=response)
    if args:
        item = dict(
            type="function_call",
            id="fc_" + call_id,
            name=TOOL,
            namespace="mcp__cccc",
            call_id=call_id,
            arguments="",
            status="in_progress",
        )
        yield dict(type="response.output_item.added", output_index=0, item=item)
        item["arguments"] = json.dumps(args)
        yield dict(
            type="response.function_call_arguments.delta", item_id=item["id"], output_index=0, delta=item["arguments"]
        )
        yield dict(
            type="response.function_call_arguments.done",
            item_id=item["id"],
            output_index=0,
            arguments=item["arguments"],
        )
    else:
        item = dict(type="message", id="msg_" + call_id, role="assistant", status="in_progress", content=[])
        part = dict(type="output_text", text="", annotations=[])
        yield dict(type="response.output_item.added", output_index=0, item=item)
        yield dict(type="response.content_part.added", item_id=item["id"], output_index=0, content_index=0, part=part)
        part["text"] = "Finished"
        yield dict(
            type="response.output_text.delta", item_id=item["id"], output_index=0, content_index=0, delta=part["text"]
        )
        item["content"] = [part]
    item["status"] = "completed"
    yield dict(type="response.output_item.done", output_index=0, item=item)
    response.update(
        status="completed",
        output=[item],
        usage=dict(input_tokens=15, output_tokens=8, total_tokens=23, input_tokens_details={"cached_tokens": 0}),
    )
    yield dict(type="response.completed", response=response)


class Model(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass  # Never log requests or headers.

    def send_json(self, data, status=200):
        payload = json.dumps(data).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(payload)))
        self.end_headers()
        self.wfile.write(payload)

    def do_GET(self):
        self.send_json({"object": "list", "data": []})

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        if "count_tokens" in self.path:
            return self.send_json({"input_tokens": 10})
        if not body.get("stream"):
            return self.send_json({})
        claude = self.path.startswith("/v1/messages")
        if not claude and not self.path.rstrip("/").endswith("/responses"):
            return self.send_json({}, 404)
        turn = self.server.turn
        prompt = json.dumps(body.get("messages" if claude else "input", []))
        args = None
        # Auxiliary requests can also contain the original message. Only
        # the member's turn can issue a call to its registered reply tool.
        if turn and offers_reply(body.get("tools", []), claude) and turn.ready.wait(5) and turn.source in prompt:
            turn.received = True
            if turn.number == 0:
                return self.send_json(
                    dict(
                        type="error",
                        error=dict(type="invalid_request_error", code="invalid_request_error", message=FAILURE),
                    ),
                    400,
                )
            if not turn.called:
                turn.called = True
                args = dict(group_id=turn.group, event_id=turn.source, to=["user"], text=turn.text, mode="send")
            elif ("tool_result" if claude else "function_call_output") in prompt and turn.text in prompt:
                # Let the observer see the new turn before we finish it. A
                # pre-existing idle state cannot stand in for its settlement.
                if not turn.working.wait(max(0, turn.deadline - time.monotonic())):
                    return self.send_json({}, 400)
                turn.returned = True
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        events = claude_events if claude else codex_events
        for event in events(body["model"], f"call_{time.monotonic_ns()}", args):
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
            self.wfile.flush()


class Turn:
    def __init__(self, group, number):
        self.group = group
        self.number = number
        self.text = f"Receipt for turn {number}"
        self.ready = threading.Event()
        self.working = threading.Event()
        self.deadline = time.monotonic() + TURN_TIMEOUT
        self.received = self.called = self.returned = False


def rpc(home, op, **args):
    address = json.loads((home / "daemon/ccccd.addr.json").read_text())
    with socket.socket(socket.AF_UNIX) as client:
        client.settimeout(10)
        client.connect(address["path"])
        client.sendall((json.dumps(dict(v=1, op=op, args=args)) + "\n").encode())
        with client.makefile("rb") as stream:
            response = json.loads(stream.readline())
    if not response["ok"]:
        raise RuntimeError(f"{op} failed: {response['error'].get('code')}")
    return response["result"]


def check_ledger(home, group, turns, deadline):
    # A quick turn can settle before the terminal writer records acceptance.
    while True:
        page = rpc(home, "ledger_search", group_id=group, limit=200)
        if page["has_more"]:
            raise AssertionError("the fixture no longer fits on one ledger page")
        events = page["events"]
        accepted = [
            (e["data"]["source_event_id"], e["data"]["actor_id"])
            for e in events
            if e["kind"] == "runtime.delivery" and e["data"]["state"] == "accepted"
        ]
        if (turns[-1].source, ACTOR) in accepted or time.monotonic() >= deadline:
            break
        time.sleep(0.1)
    if accepted != [(turn.source, ACTOR) for turn in turns]:
        raise AssertionError(
            f"expected one delivery per input to {ACTOR}, got {len(accepted)} for {len(turns)} inputs"
        )
    replies = [e["data"] for e in events if e["kind"] == "chat.message" and e["by"] == ACTOR]
    expected = [(t.source, ["user"], t.text) for t in turns if t.number]
    actual = [(m.get("reply_to"), m.get("to"), m.get("text")) for m in replies]
    if actual != expected:
        raise AssertionError(
            f"wrong reply count, source, recipient or text: expected {len(expected)} "
            f"linked replies, got {len(actual)} messages"
        )


def check_turn(home, group, model, turns):
    number = len(turns)
    turn = model.turn = Turn(group, number)
    turns.append(turn)
    message = rpc(
        home,
        "send",
        group_id=group,
        by="user",
        to=[ACTOR],
        message_mode="request_reply",
        text=f"Check local delivery {number}",
        client_id=f"input-{number}",
    )
    turn.source = message["event"]["id"]
    turn.ready.set()
    target = "error" if number == 0 else "idle"
    deadline = turn.deadline
    while True:
        state = rpc(home, "headless_status", group_id=group, actor_id=ACTOR)["state"]
        (actor,) = rpc(home, "actor_list", group_id=group)["actors"]
        status = state.get("status")
        working = actor.get("effective_working_state")
        if turn.received and status == working == "working":
            turn.working.set()
        failed = FAILURE in (state.get("reason") or "")
        if (
            turn.received
            and (not number or turn.returned)
            and actor.get("running")
            and status == working == target
            and failed == (number == 0)
        ):
            break
        if time.monotonic() >= deadline:
            if turn.called and not turn.working.is_set():
                raise AssertionError(f"turn {number}: never observed working before the final model response")
            raise AssertionError(
                f"turn {number} did not settle as {target}: model received={turn.received}, "
                f"observed working={turn.working.is_set()}, reply requested={turn.called}, "
                f"result received={turn.returned}, "
                f"status={status}, member={working}, failure marker={failed}"
            )
        time.sleep(0.2)
    check_ledger(home, group, turns, deadline)
    print(f"turn {number}: {target}, {'one reply' if number else 'no reply'}, ledger checked", flush=True)


def environment(root, project, runtime, endpoint):
    env = {"HOME": str(root), "PATH": os.environ["PATH"], "LANG": "C.UTF-8", "TERM": "dumb"}
    for key in ("CCCC_HOME", "CLAUDE_CONFIG_DIR", "CODEX_HOME", "TMPDIR"):
        directory = root / key.lower()
        directory.mkdir()
        env[key] = str(directory)
    if runtime == "claude":
        # Match the offline empty-session fixture. Trust only this disposable project.
        config = Path(env["CLAUDE_CONFIG_DIR"])
        (config / ".claude.json").write_text(
            json.dumps(
                {
                    "bypassPermissionsModeAccepted": True,
                    "hasCompletedOnboarding": True,
                    "projects": {str(project): {"hasTrustDialogAccepted": True}},
                }
            )
        )
        (config / "settings.json").write_text('{"skipDangerousModePermissionPrompt":true}')
        # Ask the test member to expose its tools directly. The model stub
        # only issues the reply call and does not implement tool search.
        provider = dict(
            CLAUDE_CONFIG_DIR=env["CLAUDE_CONFIG_DIR"],
            ANTHROPIC_BASE_URL=endpoint,
            ANTHROPIC_AUTH_TOKEN="offline-test-only",
            CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
            DISABLE_AUTOUPDATER="1",
            ENABLE_TOOL_SEARCH="false",
        )
    else:
        provider = {"CODEX_HOME": env["CODEX_HOME"]}
        (Path(env["CODEX_HOME"]) / "config.toml").write_text(f"""model_provider = "mock"
model = "gpt-5"
[model_providers.mock]
name = "local-fixture"
base_url = "{endpoint}/v1"
wire_api = "responses"
[projects."{project}"]
trust_level = "trusted"
""")
    return env | provider, provider


def verify(binary, runtime):
    print(f"Verifying {runtime}", flush=True)
    with tempfile.TemporaryDirectory(dir="/tmp") as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
        root = Path(tmp)
        project = root / "project"
        project.mkdir()
        env, provider = environment(root, project, runtime, f"http://127.0.0.1:{model.server_port}")
        for command in (binary, runtime):
            version = subprocess.check_output(
                [command, "--version"], cwd=project, env=env, stderr=subprocess.DEVNULL, text=True, timeout=10
            )
            print(version.strip(), flush=True)
        home = Path(env["CCCC_HOME"])
        model.turn = None
        threading.Thread(target=model.serve_forever, daemon=True).start()

        def daemon(*args):
            subprocess.run(
                [binary, "daemon", *args],
                env=env,
                cwd=project,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=True,
                timeout=20,
            )

        daemon("start")
        try:
            pid = rpc(home, "ping")["pid"]
            group = rpc(home, "group_create", by="user", title="Offline check")["group"]["group_id"]
            rpc(home, "attach", group_id=group, path=str(project), by="user")
            rpc(home, "actor_add", group_id=group, actor_id=ACTOR, runtime=runtime, env=provider, by="user")
            rpc(home, "group_start", group_id=group, by="user")
            turns = []
            check_turn(home, group, model, turns)
            check_turn(home, group, model, turns)
            daemon("stop", "--keep-agents")
            daemon("start")
            if pid == rpc(home, "ping")["pid"]:
                raise AssertionError("daemon was not replaced")
            (actor,) = rpc(home, "actor_list", group_id=group)["actors"]
            if not actor.get("running"):
                raise AssertionError("managed member not running after --keep-agents restart")
            check_turn(home, group, model, turns)
        finally:
            daemon("stop")
            model.shutdown()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--runtime", choices=("claude", "codex"))
    args = parser.parse_args()
    if os.geteuid() == 0 or [name for _, name in socket.if_nameindex()] != ["lo"]:
        parser.error("run unprivileged in a private network namespace with loopback only")
    binary = args.binary.resolve(strict=True)
    if binary.name != "cccc":
        parser.error("the session owner requires an executable named cccc")
    for runtime in [args.runtime] if args.runtime else ["claude", "codex"]:
        verify(binary, runtime)


if __name__ == "__main__":
    main()
