"""Exercise the installed Claude Code and Codex CLIs against a loopback model.

Linux requires an unprivileged user in a loopback-only network namespace.
Hosted Windows and macOS runners test the first reply, another after an ordinary
restart and, with --upgrade-to, another after the installer in this checkout
replaced a running CCCC. With --keep-restart, the final version must finish
an in-flight turn across a maintenance restart on supported platforms.
Each reply must continue the same conversation.
Those runners have network access. No provider account is needed.
Each CLI gets an empty project, a new daemon, and private provider state.
"""

import argparse
import json
import os
import re
import secrets
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from collections import Counter
from datetime import datetime
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


FAILURE = "offline model refused this turn"
ACTOR = "worker"
TOOL = "cccc_message_reply"
DESKTOP = sys.platform in ("win32", "darwin")
IO_TIMEOUT = 60 if DESKTOP else 30  # Starting an agent may wait 20 seconds for its tools.
TURN_TIMEOUT = 120 if DESKTOP else 30
MOCK_TOKEN = "offline-test-only"


def offers_cccc(tools):
    return any(re.match(r"mcp__cccc(__|$)", entry.get("name") or "") for entry in tools)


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
    door = Counter()  # This turn's requests as they arrive, before anything below reads or refuses them.

    def log_message(self, *args):
        pass  # Never log requests or headers.

    def parse_request(self):
        parsed = super().parse_request()
        if parsed:
            path = self.path.split("?")[0].rstrip("/").rsplit("/", 1)[-1]
            path = path if path in ("responses", "messages", "models") else "other"
            method = self.command if self.command in ("GET", "POST") else "other"
            length = self.headers.get("Content-Length", "")
            sized = "sized" if length.isdigit() else "odd length" if length else "no length"
            self.door[f"{method} {path} {sized}"] += 1
        else:
            self.door["unreadable"] += 1
        return parsed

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
        tools = body.get("tools", [])
        offered = offers_reply(tools, claude)
        ours = bool(turn and turn.ready.wait(5) and turn.source in prompt and turn.message in prompt)
        if turn:
            turn.seen.update(
                requests=1,
                with_message=int(ours),
                with_cccc_tools=int(offers_cccc(tools)),
                with_reply_tool=int(offered),
            )
        # Auxiliary requests can also contain the original message. Only
        # the member's turn can issue a call to its registered reply tool.
        if ours and offered:
            if turn.hold and turn.received and not turn.working.is_set():
                turn.repeated = True
                return self.send_json({}, 400)
            if not turn.received:
                turn.continued = turn.earlier in prompt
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
                # A reply to the original request cannot leave until the new daemon
                # has reattached the same generation. A cold restart loses this call.
                if turn.hold and not turn.working.wait(max(0, turn.deadline - time.monotonic())):
                    return self.send_json({}, 400)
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
    def __init__(self, group, number, earlier, hold):
        self.hold = hold
        self.repeated = False
        self.group = group
        self.number = number
        self.message = f"Check local delivery {number}"  # Near the end, so a message cut short does not pass.
        # Unguessable, so the next turn's first request can carry it only as history.
        self.text = f"Receipt {secrets.token_hex(6)}"
        self.earlier = earlier
        self.ready = threading.Event()
        self.working = threading.Event()
        self.deadline = time.monotonic() + TURN_TIMEOUT
        self.received = self.continued = self.called = self.returned = False
        self.seen = Counter()  # What the model was sent, for a turn that never got its reply.


def rpc(home, op, **args):
    address = json.loads((home / "daemon/ccccd.addr.json").read_text(encoding="utf-8"))
    if address["transport"] == "unix" and os.name != "nt":
        family, endpoint = socket.AF_UNIX, address["path"]
    elif address["transport"] == "tcp" and address["host"] == "127.0.0.1" and 0 < address["port"] <= 65535:
        family, endpoint = socket.AF_INET, (address["host"], address["port"])
    else:
        raise RuntimeError("unexpected daemon address")
    with socket.socket(family) as client:
        client.settimeout(IO_TIMEOUT)
        client.connect(endpoint)
        client.sendall((json.dumps(dict(v=1, op=op, args=args)) + "\n").encode())
        with client.makefile("rb") as stream:
            response = json.loads(stream.readline())
    if not response["ok"]:
        error = RuntimeError(f"{op} failed: {response['error'].get('code')}")
        error.detail = response["error"].get("message")
        raise error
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


def check_turn(home, group, model, turns, number, before_reply=None):
    print(f"turn {number}: delivery", flush=True)
    earlier = turns[-1].text if turns and turns[-1].number else ""
    Model.door.clear()
    turn = model.turn = Turn(group, number, earlier, before_reply is not None)
    turns.append(turn)
    message = rpc(
        home,
        "send",
        group_id=group,
        by="user",
        to=[ACTOR],
        message_mode="request_reply",
        text=turn.message,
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
        if turn.received and status == working == "working" and not turn.working.is_set():
            if before_reply:
                before_reply()
            turn.working.set()
        if turn.repeated:
            raise AssertionError("model request repeated while the first response was held")
        failed = FAILURE in (state.get("reason") or "")
        if (
            turn.received
            and (not number or (turn.called and turn.returned))
            and actor.get("running")
            and status == working == target
            and failed == (number == 0)
        ):
            break
        if time.monotonic() >= deadline:
            fields = (
                "effective_working_state", "effective_working_reason", "runtime_confirmation_required",
                "runtime_confirmation_pause_reason", "runtime_session_refused_reason",
                "runtime_session_last_resume_error", "runtime_start_error", "last_error",
            )
            details = [f"status: {status}", state.get("reason") or ""]
            details.extend(f"{k.removeprefix('runtime_')}: {actor[k]}" for k in fields if actor.get(k))
            model.reason = "\n".join(filter(None, details))
            try:
                screen = rpc(home, "terminal_tail", group_id=group, actor_id=ACTOR, max_chars=3000)["text"]
                shown = turn.message in " ".join(screen.split())
                words = filter(None, map(plain_words, screen.splitlines()))
                model.screen = "\n".join([*words, f"this turn's message shown: {shown}"])
            except (OSError, LookupError, RuntimeError, ValueError) as error:
                model.screen = f"unreadable {type(error).__name__}"
            if not actor.get("running"):
                raise AssertionError(f"turn {number}: member not running")
            if not turn.received:
                page = rpc(home, "ledger_search", group_id=group, limit=200)
                delivered = any(
                    e["kind"] == "runtime.delivery"
                    and e["data"]["source_event_id"] == turn.source
                    and e["data"]["state"] == "accepted"
                    for e in page["events"]
                )
                stage = "model request with reply tool" if delivered else "delivery"
                raise AssertionError(f"turn {number}: no {stage} observed; model saw {dict(turn.seen)}")
            if number and not turn.called:
                raise AssertionError(f"turn {number}: reply tool call missing")
            if turn.called and not turn.working.is_set():
                raise AssertionError(f"turn {number}: never observed working before the final model response")
            if turn.called and not turn.returned:
                raise AssertionError(f"turn {number}: reply tool result missing")
            raise AssertionError(
                f"turn {number} did not settle as {target}: model received={turn.received}, "
                f"observed working={turn.working.is_set()}, reply requested={turn.called}, "
                f"result received={turn.returned}, "
                f"status={status}, member={working}, failure marker={failed}"
            )
        time.sleep(0.2)
    if not turn.continued:
        raise AssertionError(f"turn {number}: started a conversation without the earlier reply")
    check_ledger(home, group, turns, deadline)
    print(f"turn {number}: {target}, {'one reply' if number else 'no reply'}, ledger checked", flush=True)


def wait_for_member(home, group):
    # The next message must not be what starts the member.
    deadline = time.monotonic() + TURN_TIMEOUT
    while not rpc(home, "actor_list", group_id=group)["actors"][0].get("running"):
        if time.monotonic() >= deadline:
            raise AssertionError("managed member did not start again by itself")
        time.sleep(0.2)


def install(binary, version, env):
    scripts = Path(__file__).resolve().parents[1]
    if os.name == "nt":
        command = ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", scripts / "install.ps1"]
    else:
        command = ["sh", scripts / "install.sh"]
    env = env | dict(CCCC_VERSION=version, CCCC_INSTALL_DIR=str(binary.parent), CCCC_NO_MODIFY_PATH="1")
    if source := os.environ.get("CCCC_RELEASE_BASE_URL"):
        env["CCCC_RELEASE_BASE_URL"] = source
    subprocess.run(command, env=env, stdin=subprocess.DEVNULL, check=True, timeout=180)


def environment(root, project, runtime, endpoint):
    env = {"HOME": str(root), "PATH": os.environ["PATH"], "LANG": "C.UTF-8", "TERM": "dumb"}
    for key in ("CCCC_HOME", "CLAUDE_CONFIG_DIR", "CODEX_HOME", "TMPDIR"):
        directory = root / key.lower()
        directory.mkdir()
        env[key] = str(directory)
    if os.name == "nt":
        env.update({k: os.environ[k] for k in ("SystemRoot", "SystemDrive", "ComSpec", "PATHEXT")})
        env.update(USERPROFILE=str(root), TEMP=env["TMPDIR"], TMP=env["TMPDIR"])
        # Windows reports no home directory while these folders are missing.
        for key, name in (("APPDATA", "Roaming"), ("LOCALAPPDATA", "Local")):
            directory = root / "AppData" / name
            directory.mkdir(parents=True)
            env[key] = str(directory)
    if runtime == "claude":
        # Match the offline empty-session fixture. Trust only this disposable project.
        config = Path(env["CLAUDE_CONFIG_DIR"])
        (config / ".claude.json").write_text(
            json.dumps(
                {
                    "bypassPermissionsModeAccepted": True,
                    "hasCompletedOnboarding": True,
                    "projects": {
                        key: {"hasTrustDialogAccepted": True} for key in (str(project), project.as_posix())
                    },
                }
            )
        )
        (config / "settings.json").write_text('{"skipDangerousModePermissionPrompt":true}')
        # Ask the test member to expose its tools directly. The model stub
        # only issues the reply call and does not implement tool search.
        provider = dict(
            CLAUDE_CONFIG_DIR=env["CLAUDE_CONFIG_DIR"],
            ANTHROPIC_BASE_URL=endpoint,
            ANTHROPIC_AUTH_TOKEN=MOCK_TOKEN,
            CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
            DISABLE_AUTOUPDATER="1",
            ENABLE_TOOL_SEARCH="false",
        )
    else:
        provider = {"CODEX_HOME": env["CODEX_HOME"]}
        config = f"""model_provider = "mock"
model = "gpt-5"
[model_providers.mock]
name = "local-fixture"
base_url = "{endpoint}/v1"
wire_api = "responses"
[projects.{json.dumps(str(project), ensure_ascii=False)}]
trust_level = "trusted"
"""
        (Path(env["CODEX_HOME"]) / "config.toml").write_text(config, encoding="utf-8")
    return env | provider, provider


def supports_keep(version, runtime):
    # A release that ought to support keep must fail the check if it regresses.
    minimum = {"win32": (0, 4, 85), "darwin": (0, 4, 59)}.get(sys.platform)
    if not minimum:
        return True
    match = re.fullmatch(r"(\d+)\.(\d+)\.(\d+)(?:[-+][a-zA-Z0-9.+-]+)?", version)
    if not match:
        raise RuntimeError("unexpected daemon version")
    if tuple(map(int, match.groups())) >= minimum:
        return True
    message = (
        f"SKIPPED --keep-agents for {runtime} on {sys.platform}: CCCC {version} predates "
        f"support in {'.'.join(map(str, minimum))}. Only the other checks ran."
    )
    print(f"::warning::{message}", flush=True)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as output:
            print(message, file=output)
    return False


def verify(binary, runtime, first_reply, upgrade_to, keep_restart=False, require_keep=False):
    print(f"Verifying {runtime}: installation", flush=True)
    Model.door.clear()  # A failure before the first turn must not report the previous runtime's requests.
    parent = None if os.name == "nt" else "/tmp"
    # Windows can still hold the updated program briefly after its daemon stops.
    directory = tempfile.TemporaryDirectory(dir=parent, ignore_cleanup_errors=os.name == "nt")
    with directory as tmp, ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
        root = Path(tmp).resolve()
        project = root / "project"
        project.mkdir()
        env, provider = environment(root, project, runtime, f"http://127.0.0.1:{model.server_port}")
        if first_reply and sys.platform != "darwin":
            env.update(CCCC_DAEMON_TRANSPORT="tcp", CCCC_DAEMON_HOST="127.0.0.1", CCCC_DAEMON_PORT="0")
        cli = shutil.which(runtime + ".cmd" if os.name == "nt" else runtime, path=env["PATH"])
        if not cli:
            raise RuntimeError(f"{runtime} not installed")
        if upgrade_to:
            # Update a copy, never the installation that was passed in.
            installed = root / "installed"
            installed.mkdir()
            for name in (binary.name, ".cccc-standalone"):
                shutil.copy2(binary.parent / name, installed)
            binary = installed / binary.name
        for command in (binary, cli):
            version = subprocess.check_output(
                [command, "--version"], cwd=project, env=env, stderr=subprocess.DEVNULL, text=True, timeout=IO_TIMEOUT
            )
            print(version.strip(), flush=True)
            if command == binary and version.split()[-1] == upgrade_to:
                raise RuntimeError(f"{upgrade_to} is already installed")
        home = Path(env["CCCC_HOME"])
        model.turn = None
        threading.Thread(target=model.serve_forever, daemon=True).start()

        launch = dict(
            env=env, cwd=project, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
        )

        def daemon(*args):
            subprocess.run([binary, "daemon", *args], **launch, check=True, timeout=60 if DESKTOP else 20)

        process = None
        log = root / "daemon.stderr"

        def daemon_run():
            nonlocal process
            with log.open("ab") as output:
                process = subprocess.Popen([binary, "daemon", "run"], **(launch | {"stderr": output}))
            deadline = time.monotonic() + (60 if DESKTOP else 20)
            while True:
                if process.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("daemon startup failed before it answered")
                try:
                    if rpc(home, "ping")["pid"] == process.pid:
                        return
                except (OSError, ValueError):
                    pass  # No address yet, or the previous daemon's.
                time.sleep(0.1)

        def restart_kept():
            old_pid = rpc(home, "ping")["pid"]
            result = subprocess.run(
                [binary, "daemon", "stop", "--keep-agents"],
                **(launch | {"stdout": subprocess.PIPE}), check=True, timeout=60,
            )
            stopped = json.loads(result.stdout)
            receipt = stopped.get("receipt")
            if not receipt or len(receipt["retained"]) != 1:
                raise AssertionError("expected a receipt retaining exactly one member")
            (member,) = receipt["retained"]
            if not (
                stopped["shutting_down"] and stopped["mode"] == receipt["mode"] == "preserve_agents"
                and stopped["request_id"] and stopped["request_id"] == receipt["request_id"]
                and receipt["daemon_pid"] == old_pid
                and receipt["unconfirmed"] == receipt["confirmed_stopped"] == []
                and member["group_id"] == group and member["actor_id"] == ACTOR
                and member.get("generation") and member.get("owner_id")
            ):
                raise AssertionError("the maintenance exit did not confirm this member")
            # After an update the installer started a detached daemon. Otherwise
            # our own foreground process must leave before it is replaced.
            if process.wait(timeout=IO_TIMEOUT) != 0:
                raise RuntimeError("daemon exited abnormally")
            daemon_run()
            ping = rpc(home, "ping")
            if ping["pid"] == old_pid or ping.get("retained_agents") != [member]:
                raise AssertionError("new daemon did not retain the same member and generation")
            wait_for_member(home, group)
            print("same member generation retained, releasing model response", flush=True)

        print("daemon startup", flush=True)
        try:
            if first_reply:
                daemon_run()
            else:
                daemon("start")
            pid = rpc(home, "ping")["pid"]
            print("member startup", flush=True)
            group = rpc(home, "group_create", by="user", title="Loopback check")["group"]["group_id"]
            rpc(home, "attach", group_id=group, path=str(project), by="user")
            rpc(home, "actor_add", group_id=group, actor_id=ACTOR, runtime=runtime, env=provider, by="user")
            rpc(home, "group_start", group_id=group, by="user")
            turns = []
            if not first_reply:
                check_turn(home, group, model, turns, 0)
            check_turn(home, group, model, turns, 1)
            if first_reply:
                print("ordinary restart", flush=True)
                daemon("stop")
                if process.wait(timeout=IO_TIMEOUT) != 0:
                    raise RuntimeError("daemon exited abnormally")
                daemon_run()
                wait_for_member(home, group)
            else:
                daemon("stop", "--keep-agents")
                daemon("start")
                if pid == rpc(home, "ping")["pid"]:
                    raise AssertionError("daemon was not replaced")
                (actor,) = rpc(home, "actor_list", group_id=group)["actors"]
                if not actor.get("running"):
                    raise AssertionError("managed member not running after --keep-agents restart")
            check_turn(home, group, model, turns, 2)
            if upgrade_to:
                print(f"update to {upgrade_to} while running", flush=True)
                install(binary, upgrade_to, env)
                if process.wait(timeout=IO_TIMEOUT) != 0:
                    raise RuntimeError("daemon exited abnormally")
                try:
                    version = rpc(home, "version")["version"]
                except OSError:
                    raise AssertionError("the installer did not start CCCC again") from None
                if version != upgrade_to:
                    raise AssertionError(f"the daemon runs {version} after the update")
                wait_for_member(home, group)
                check_turn(home, group, model, turns, 3)
            if keep_restart:
                version = rpc(home, "version")["version"]
                # A checkout build still reports the previous release number before tagging.
                if require_keep or supports_keep(version, runtime):
                    print(f"keep restart on CCCC {version}", flush=True)
                    check_turn(home, group, model, turns, len(turns) + 1, before_reply=restart_kept)
        finally:
            failed = sys.exc_info()[1]
            try:
                if not process or process.poll() is None or upgrade_to or keep_restart:
                    try:
                        daemon("stop")
                    except subprocess.SubprocessError:
                        if not failed:
                            raise
                if process and process.wait(timeout=IO_TIMEOUT) != 0 and not failed:
                    raise RuntimeError("daemon exited abnormally")
            finally:
                model.shutdown()
                if process and process.poll() is None:
                    process.kill()
                    process.wait(timeout=IO_TIMEOUT)
                if first_reply and (error := sys.exc_info()[1]):
                    diagnostics("daemon", log.read_text(encoding="utf-8", errors="replace") if log.exists() else "")
                    diagnostics("member", getattr(model, "reason", None))
                    diagnostics("terminal", getattr(model, "screen", None))
                    diagnostics("RPC", getattr(error, "detail", None))
                    diagnostics("requests", dict(Model.door) or "none")
                    if runtime == "codex":
                        diagnostics("Codex", codex_record(Path(env["CODEX_HOME"])))


CODEX_KINDS = {
    "session_meta", "turn_context", "world_state", "compacted", "event_msg", "response_item", "thread_settings_applied",
    "task_started", "user_message", "agent_message", "task_complete", "turn_aborted", "message", "function_call",
    "function_call_output", "reasoning", "user", "assistant", "developer", "interrupted", "replaced", "review_ended",
    "budget_limited",
}


def codex_record(home):
    """What Codex itself wrote about its turns: known kinds and seconds since the first record, never content."""
    lines = []
    for path in sorted((home / "sessions").rglob("*.jsonl")):
        first = None
        try:
            rows = path.read_text(encoding="utf-8", errors="replace").splitlines()
        except OSError:
            lines.append("unreadable file")
            continue
        for line in rows:
            try:
                row = json.loads(line)
                payload = row["payload"]
                at = datetime.fromisoformat(row["timestamp"]).timestamp()
                kinds = [row["type"], *(payload.get(key) for key in ("type", "role", "reason"))]
            except (ValueError, LookupError, TypeError, AttributeError):
                lines.append("unreadable record")
                continue
            if "token_count" in kinds:
                continue
            first = at if first is None else first
            kinds = [kind if kind in CODEX_KINDS else "other" for kind in kinds if isinstance(kind, str)]
            if "task_complete" in kinds:
                kinds += [f"has {key}" for key in ("error", "last_agent_message") if payload.get(key) is not None]
            lines.append(f"{at - first:.1f}s {' '.join(kinds)}")
    return "\n".join(lines) or "no session file"


def plain_words(line):
    """Enough to tell which screen this is. Links, paths and anything with digits or dashes stay out."""
    return " ".join(re.findall(r"(?:(?<=\s)|(?<=\s[\[(])|^[\[(]?)(?![A-Z]{4})([A-Za-z']+)(?=[].,:;!?)]*(?:\s|$))", line))


def diagnostics(source, text):
    # Fixture data only. Suppress credential fields and opaque values before truncation.
    for line in str(text or "").splitlines()[-40:]:
        line = line.replace(MOCK_TOKEN, "***")
        if re.search(r"authorization|bearer|password|secret|token|api[_-]?key|cookie|credential", line, re.I):
            line = "***"
        line = re.sub(r"[A-Za-z0-9+_-]{32,}", "***", line).replace("::", ": :")
        print(f"{source}: {line[:300]}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--runtime", choices=("claude", "codex"))
    parser.add_argument(
        "--first-reply", action="store_true", help="test a first reply and another after an ordinary restart"
    )
    parser.add_argument(
        "--keep-restart", action="store_true", help="also keep a turn running across a final restart"
    )
    parser.add_argument(
        "--require-keep", action="store_true", help="test keep even on an unversioned candidate build"
    )
    parser.add_argument(
        "--upgrade-to",
        metavar="VERSION",
        default=os.environ.get("UPGRADE_TO"),
        help="then update a copy to this release and test another reply",
    )
    args = parser.parse_args()
    if args.require_keep and not args.keep_restart:
        parser.error("--require-keep requires --keep-restart")
    if args.keep_restart and not args.first_reply:
        parser.error("--keep-restart requires --first-reply")
    if args.upgrade_to and not args.first_reply:
        parser.error("--upgrade-to requires --first-reply")
    if sys.platform == "linux":
        if os.geteuid() == 0 or [name for _, name in socket.if_nameindex()] != ["lo"]:
            parser.error("run unprivileged in a private network namespace with loopback only")
    elif not (
        DESKTOP and args.first_reply
        and os.environ.get("GITHUB_ACTIONS") == "true"
        and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"
    ):
        parser.error("desktop first-reply checks require a GitHub-hosted runner with --first-reply")
    binary = args.binary.resolve(strict=True)
    if binary.name != ("cccc.exe" if os.name == "nt" else "cccc"):
        parser.error("use the installed cccc executable with its original name")
    for runtime in [args.runtime] if args.runtime else ["claude", "codex"]:
        verify(binary, runtime, args.first_reply, args.upgrade_to, args.keep_restart, args.require_keep)


if __name__ == "__main__":
    main()
