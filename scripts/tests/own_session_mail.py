"""Check a reply in a user-opened CLI, using real native integration and a loopback model.

Run in a disposable, loopback-only Linux namespace or on a GitHub-hosted
desktop runner. The shell provides a terminal without a managed actor identity.
Claude Code preapproves only history and reply, so this skips the user's
first automatic permission check or prompt. Codex preapproves only reply.
When an administrator launch disables Codex's shared server on Windows,
report that native delivery was not tested in both the warning and job summary.
"""

import argparse
import base64
import json
import os
import re
import secrets
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path, PureWindowsPath

sys.path.insert(0, str(Path(__file__).resolve().parent))
import managed_cli_turns as cli


HISTORY = "cccc_message_history"
WINDOWS = os.name == "nt"


def wait(label, check, timeout=60):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if value := check():
            print(f"Verified {label}", flush=True)
            return value
        time.sleep(0.2)
    raise TimeoutError(label)


class Shell:
    """Drive the ordinary Group terminal through its public framed input stream."""

    def __init__(self, home, project):
        group = cli.rpc(home, "group_create", by="user", title="Shell")["group"]["group_id"]
        cli.rpc(home, "attach", by="user", group_id=group, path=str(project))
        target = dict(group_id=group, by="user")
        terminal = cli.rpc(home, "group_terminal_start", **target, cols=120, rows=36)
        addr = json.loads((home / "daemon/ccccd.addr.json").read_text(encoding="utf8"))
        if addr["transport"] == "tcp" and addr["host"] == "127.0.0.1":
            self.sock = socket.create_connection(("127.0.0.1", addr["port"]), timeout=20)
        elif not WINDOWS and addr["transport"] == "unix":
            self.sock = socket.socket(socket.AF_UNIX)
            self.sock.settimeout(20)
            self.sock.connect(addr["path"])
        else:
            raise RuntimeError("Unexpected daemon address")
        args = dict(target, generation=terminal["generation"], takeover=True, bootstrap="snapshot_v1")
        self.sock.sendall(json.dumps(dict(v=1, op="group_terminal_attach", args=args)).encode() + b"\n")
        with self.sock.makefile("rb", buffering=0) as stream:
            response = json.loads(stream.readline())
        if not response["ok"] or not response["result"]["terminal_writable"]:
            raise RuntimeError("Could not control fixture terminal")
        self.sock.settimeout(None)
        self.output = bytearray()
        threading.Thread(target=self.pump, daemon=True).start()

    def pump(self):
        tail = b""
        try:
            while chunk := self.sock.recv(65536):
                self.output.extend(chunk)
                # The real TUI queries the cursor position on startup.
                for _ in range((tail + chunk).count(b"\x1b[6n")):
                    self.keys("\x1b[1;1R")
                tail = (tail + chunk)[-3:]
        except OSError:
            pass  # The socket closes at teardown.

    def keys(self, text):
        data = text.encode()
        self.sock.sendall(len(data).to_bytes(4, "big") + data)

    def line(self, text):
        self.keys(text)
        time.sleep(0.5)  # Keep Enter separate from text paste.
        self.keys("\r")

    def screen(self):
        return re.sub(r"\x1b(\[[0-9;?<>=]*[ -/]*[@-~]|\][^\x07\x1b]*(\x07|\x1b\\)|[()][A-Z0-9]|[=>78])",
                      " ", self.output.decode("utf8", "replace"))

    def shows(self, text):
        return text in "".join(self.screen().split())


def original_text(entries, runtime, call_id):
    if runtime == "codex":
        result = next(e["output"] for e in entries if e.get("call_id") == call_id
                      and e["type"] == "function_call_output")
        result = result.split("\nOutput:\n", 1)[-1]
    else:
        result = next(p["content"] for e in entries if isinstance(e.get("content"), list)
                      for p in e["content"] if p.get("tool_use_id") == call_id)
        if isinstance(result, list):
            result = "".join(block.get("text", "") for block in result)
    return json.loads(result)["delivery_text"]


class Conversation:
    """Only the current tool's own output can advance the test to the next action."""

    def __init__(self, runtime):
        self.runtime = runtime
        self.typed = "Open the parser " + secrets.token_hex(6)
        self.text = f"First line {secrets.token_hex(6)}\n第二行：请看解析器\nLast line {secrets.token_hex(6)}"
        self.answer = "Answer " + secrets.token_hex(6)
        self.after = "After disable " + secrets.token_hex(6)
        self.lock = threading.Lock()
        self.prompt = self.typed
        self.prompt_seen = threading.Event()
        self.tools_ready = self.returned = self.late = False
        self.source = self.read_call = self.reply_call = None

    def start(self, shell):
        # Claude can answer before MCP finishes loading. Only this fixture's
        # typed turns may repeat. Send the actual Group message exactly once.
        deadline = time.monotonic() + 60
        while time.monotonic() < deadline:
            shell.line(self.prompt)
            if not self.prompt_seen.wait(max(0, deadline - time.monotonic())):
                raise TimeoutError("No model turn for typed input")
            if self.tools_ready:
                print("Verified typed input and native reply tool availability", flush=True)
                return
            with self.lock:
                self.prompt = "Check again " + secrets.token_hex(6)
                self.prompt_seen.clear()
        raise TimeoutError("Native reply tool not available on typed turns")

    def step(self, body, call_id):
        entries = body["input" if self.runtime == "codex" else "messages"]
        prompt = json.dumps(entries, ensure_ascii=False)
        with self.lock:
            if self.after in prompt:
                self.late = True
            tools = body.get("tools", [])
            offered = cli.offers_reply(tools, self.runtime)
            if tools and self.prompt in prompt:
                self.tools_ready = offered
                self.prompt_seen.set()
            if not offered:
                return  # Title generation and other auxiliary requests.
            if not self.source or self.source not in prompt:
                return
            if self.typed not in prompt:
                raise AssertionError("Incoming message lost the earlier native conversation")
            args = dict(group_id=self.group, event_id=self.source)
            if not self.read_call:
                self.read_call = call_id
                return HISTORY, args
            done = cli.result_ids(entries, self.runtime)
            if self.read_call in done and not self.reply_call:
                if self.text not in original_text(entries, self.runtime, self.read_call):
                    raise AssertionError("Native history tool did not return the complete message")
                self.reply_call = call_id
                return cli.TOOL, dict(args, to=["user"], text=self.answer, mode="send")
            if self.reply_call and self.reply_call in done:
                self.returned = True


class Model(cli.Model):
    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length", 0))) or b"{}")
        if "count_tokens" in self.path:
            return self.send_json({"input_tokens": 10})
        if not body.get("stream"):
            return self.send_json({})
        chat = self.server.chat
        call_id = f"call_{time.monotonic_ns()}"
        call = chat.step(body, call_id)
        events = cli.codex_events if chat.runtime == "codex" else cli.claude_events
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for event in events(body["model"], call_id, call and call[1], tool=call and call[0]):
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
            self.wfile.flush()


def check_mail(home, chat, member, disable):
    def send(text):
        return cli.rpc(home, "send", group_id=chat.group, by="user", to=[member],
                       message_mode="request_reply", text=text, client_id=secrets.token_hex(8))["event"]["id"]

    def ledger():
        page = cli.rpc(home, "ledger_search", group_id=chat.group, limit=200)
        if page["has_more"]:
            raise AssertionError("Unexpected ledger size")
        return page["events"]

    def states(events, source):
        return [e["data"]["state"] for e in events if e["kind"] == "runtime.delivery"
                and e["data"].get("source_event_id") == source and e["data"].get("actor_id") == member]

    with chat.lock:
        chat.source = send(chat.text)
    wait("full text in the same conversation and reply result back at the model", lambda: chat.returned)
    wait("delivery receipt", lambda: "accepted" in states(ledger(), chat.source))
    disable()
    late = send(chat.after)
    time.sleep(12)
    events = ledger()
    replies = [e["data"] for e in events if e["kind"] == "chat.message" and e["by"] == member]
    if [(m.get("reply_to"), m.get("to"), m["text"]) for m in replies] != [(chat.source, ["user"], chat.answer)]:
        raise AssertionError("Wrong number, author, recipient, text or parent for the reply")
    if states(events, chat.source).count("accepted") != 1 or states(events, late) or chat.late:
        raise AssertionError("Unexpected delivery before or after disabling native integration")
    print("Verified one linked reply and no delivery for 12 seconds after disable", flush=True)


def report_windows_codex(home, source_id, env):
    # The foreground hook can inherit a different PATH from a shared server.
    # Record only file names in this disposable home. This is not a delivery check.
    program = image = "unavailable"
    proxy = None
    try:
        path = home / "state/local_sessions" / (source_id.replace(":", "%3A") + ".json")
        record = json.loads(path.read_text(encoding="utf8"))
        if record["source_id"] != source_id:
            raise ValueError("Source changed")
        program = PureWindowsPath(record.get("codex_program") or "").name or program
        if program.lower() in {"codex.exe", "codex.cmd", "codex.bat"} and Path(record["codex_program"]).is_absolute():
            proxy = record["codex_program"]
        host = record["host"]
        command = (f"$p = Get-Process -Id {int(host['pid'])} -ErrorAction Stop; "
                   f"if ($p.StartTime.ToFileTimeUtc() -eq {int(host['started'])}) "
                   "{ [IO.Path]::GetFileName($p.Path) }")
        result = subprocess.run(["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", command],
                                env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=30, check=True)
        image = PureWindowsPath(result.stdout.strip()).name or image
    except (OSError, ValueError, TypeError, KeyError, subprocess.SubprocessError):
        pass
    print(f"Codex registration: program={program}, host={image}. Foreground and shared PATH may differ.", flush=True)

    return proxy


def windows_elapsed_ms(command, env):
    # Keep the checkout as cwd so a slow launcher cannot pin the temporary directory.
    quiet = dict(stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    start = time.monotonic()
    try:
        with subprocess.Popen(command, cwd=Path(__file__).resolve().parents[2], env=env, **quiet) as child:
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                # The resolved program can be an npm .cmd with Node and Codex descendants.
                try:
                    subprocess.run(["taskkill.exe", "/T", "/F", "/PID", str(child.pid)], timeout=5, **quiet)
                finally:
                    if child.poll() is None:
                        child.kill()
                return "timeout"
            return str(round(1000 * (time.monotonic() - start)))
    except (OSError, ValueError, subprocess.SubprocessError):
        return "unavailable"


def time_windows_codex(binary, proxy, env):
    # Independent startup samples, not a trace of the hook. With stdin closed
    # the proxy never receives a thread lookup or a message.
    for name, command in (
        ("PowerShell", ["powershell.exe", "-NoProfile", "-NonInteractive", "-Command", "exit"]),
        ("CCCC", [binary, "--version"]),
        ("registered proxy", [proxy, "app-server", "proxy"] if proxy else None),
    ):
        samples = [windows_elapsed_ms(command, env) for _ in range(2)] if command else []
        print(f"Windows {name} elapsed ms: {', '.join(samples) or 'unavailable'}", flush=True)


def mark_windows_hooks(codex_home, marks):
    """Tracing only: the same hook also leaves the time it reached each stage in a private folder."""
    path = codex_home / "hooks.json"
    config = json.loads(path.read_text(encoding="utf8"))
    originals = {}

    def stamp(name, value="''"):
        target = str(marks / name).replace("'", "''")
        return f"[IO.File]::WriteAllText('{target}', [string]({value}))"

    for event in ("SessionStart", "UserPromptSubmit"):
        hook = config["hooks"][event][0]["hooks"][0]
        originals[event] = hook["commandWindows"]
        launcher, encoded = hook["commandWindows"].rsplit(" ", 1)
        script = base64.b64decode(encoded).decode("utf-16-le")
        call, leave = "[Console]::In.ReadToEnd() | & ", "exit $LASTEXITCODE"
        if script.count(call) != 1 or script.count(leave) != 1:
            raise ValueError("Unexpected hook")
        script = script.replace(call, "$body = [Console]::In.ReadToEnd()\n" + stamp(event + ".read", "$utf8.GetByteCount($body)") + "\n$body | & ")
        script = script.replace(leave, "$code = $LASTEXITCODE\n" + stamp(event + ".left", "$code") + "\nexit $code")
        script = stamp(event + ".inner") + "\n" + script
        encoded = base64.b64encode(script.encode("utf-16-le")).decode("ascii")
        hook["commandWindows"] = f"{stamp(event + '.outer')}\n{launcher} {encoded}"
    path.write_text(json.dumps(config), encoding="utf8")
    return originals


def report_windows_marks(marks, opened):
    print("Windows hook marks: a missing outer mark means nothing if Codex runs hooks with cmd.exe.", flush=True)
    for event in ("SessionStart", "UserPromptSubmit"):
        stages = []
        for name in ("outer", "inner", "read", "left"):
            path = marks / f"{event}.{name}"
            stages.append(f"{name}={round((path.stat().st_mtime - opened) * 1000)}" if path.is_file() else f"{name}=none")
        size, code = ((marks / f"{event}.{name}").read_text(encoding="utf8") if (marks / f"{event}.{name}").is_file()
                      else "none" for name in ("read", "left"))
        print(f"Windows hook {event} ms after opening Codex: {', '.join(stages)}, bytes={size}, exit={code}", flush=True)


def replay_windows_hook(home, project, command, env):
    # The registered command in the shells Codex can choose, without Codex and with a longer limit.
    for shell in ("pwsh.exe", "powershell.exe"):
        for number in (1, 2):
            session = f"replay-{shell.split('.')[0]}-{number}"
            event = dict(session_id=session, cwd=str(project), hook_event_name="UserPromptSubmit", prompt="replay")
            start = time.monotonic()
            with subprocess.Popen([shell, "-NoProfile", "-Command", command], cwd=project, env=env, stdin=subprocess.PIPE,
                                  stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
                                  creationflags=subprocess.CREATE_NO_WINDOW) as child:
                try:
                    child.communicate(json.dumps(event).encode(), timeout=20)
                    result = f"exit={child.returncode}"
                except subprocess.TimeoutExpired:
                    result = "exit=timeout"
                    try:
                        subprocess.run(["taskkill.exe", "/T", "/F", "/PID", str(child.pid)], stdin=subprocess.DEVNULL,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
                    finally:
                        if child.poll() is None:
                            child.kill()
            elapsed = round(1000 * (time.monotonic() - start))
            listed = (home / "state/local_sessions" / f"codex%3A{session}.json").is_file()
            print(f"Windows hook replay {shell} {number}: ms={elapsed}, {result}, registered={listed}", flush=True)


def exercise(root, model, binary, chat, trace=False):
    runtime = chat.runtime
    project = root / "project"
    project.mkdir()
    env, _ = cli.environment(root, project, runtime, f"http://127.0.0.1:{model.server_port}")
    env["TERM"] = "xterm-256color"
    home = Path(env["CCCC_HOME"])
    program = shutil.which(runtime + ".cmd" if WINDOWS else runtime, path=env["PATH"])
    if not program:
        raise RuntimeError(f"{runtime} not installed")
    admin = False
    if WINDOWS:
        import ctypes
        admin = bool(ctypes.windll.shell32.IsUserAnAdmin())
        print("Windows admin:", admin, flush=True)
    if runtime == "claude":
        settings = Path(env["CLAUDE_CONFIG_DIR"]) / "settings.json"
        allow = ["mcp__cccc__" + name for name in (HISTORY, cli.TOOL)]
        settings.write_text(json.dumps({"permissions": {"allow": allow}}), encoding="utf8")
    else:
        config = Path(env["CODEX_HOME"]) / "config.toml"
        config.write_text("check_for_update_on_startup = false\n" + config.read_text(encoding="utf8")
                          + "\n[features]\ndaemon_auto_start = true\n", encoding="utf8")

    def run(exe, *args, stage=None):
        # The CLI may print provider configuration. Do not echo it on failure.
        result = subprocess.run([exe, *args], cwd=project, env=env, stdin=subprocess.DEVNULL,
                                capture_output=True, timeout=90)
        if stage and WINDOWS and runtime == "codex":
            print(f"Windows startup {stage} exit: {result.returncode}", flush=True)
        result.check_returncode()
        if args == ("--version",):
            print(result.stdout.decode("utf8").strip(), flush=True)

    def sources():
        return [s for s in cli.rpc(home, "local_session_list", by="user", include_offline=True)["sources"]
                if s["runtime"] == runtime]

    def disable():
        if [(s["source_id"], s["native_session_id"]) for s in sources() if s["connected"]] != [
            (sid, source["native_session_id"])
        ]:
            raise AssertionError("The original session is no longer the only connected source")
        run(binary, "sessions", "disable", "--runtime", runtime)
        if any(s["connected"] for s in sources()):
            raise AssertionError("Source still connected after disable")

    shell = None
    proxy = None
    opened = None
    run(binary, "--version", stage="CCCC")
    run(program, "--version", stage="Codex")
    run(binary, "daemon", "start", stage="daemon")
    try:
        run(binary, "sessions", "enable", "--runtime", runtime)
        if runtime == "codex":
            with config.open("a", encoding="utf8") as stream:
                stream.write(f'\n[mcp_servers.cccc.tools.{cli.TOOL}]\napproval_mode = "approve"\n')
        if trace:
            marks = root / "marks"
            marks.mkdir()
            hooks = mark_windows_hooks(Path(env["CODEX_HOME"]), marks)
        shell = Shell(home, project)
        time.sleep(1)
        opened = time.time()
        if WINDOWS:
            # Use the resolved .cmd, not npm's PowerShell script.
            shell.line("& '" + program.replace("'", "''") + "'")
        else:
            # A login shell can replace the PATH used by the hook to find Codex.
            shell.line("export PATH=" + shlex.quote(env["PATH"]) + "; " + shlex.quote(program))
        if runtime == "claude":
            wait("Claude Code banner", lambda: shell.shows("ClaudeCodev"))
        else:
            wait("Codex hook review in the temporary home", lambda: shell.shows("Trustallandcontinue"))
            shell.line("2")
        time.sleep(3)
        chat.start(shell)
        if trace:
            time.sleep(8)
            print("Native sources:", len(sources()), flush=True)
            words = (cli.plain_words(line) for line in shell.screen().splitlines())
            cli.diagnostics("terminal", "\n".join(filter(None, words)))
            return
        source = wait("native registration", lambda: next(iter(sources()), None))
        sid = source["source_id"]
        if WINDOWS and runtime == "codex":
            proxy = report_windows_codex(home, sid, env)
        if runtime == "codex" and not source["connected"]:
            state = cli.rpc(home, "local_session_recheck", by="user", source_id=sid)["diagnostic"]["state"]
            print("Codex receive check:", state, flush=True)
            if (admin and shell.shows("Runningasadministrator:sharedbackgroundserverdisabled")
                    and not any(s["connected"] for s in sources())):
                return cli.skipped("Codex disabled its shared server in this Windows administrator terminal. "
                                   "Native delivery was not tested.")
        wait("same source ready", lambda: any(s["source_id"] == sid and s["connected"] for s in sources()))
        chat.group = cli.rpc(home, "local_session_conversation", by="user", source_ids=[sid])["group_id"]
        member, = cli.rpc(home, "actor_list", group_id=chat.group)["actors"]
        if member["external_session_id"] != sid:
            raise AssertionError("Unexpected native member")
        if runtime == "codex":
            check = cli.rpc(home, "local_session_refresh", by="user", group_id=chat.group, actor_id=member["id"])
            print("Codex shared thread:", check["refresh_status"], check["recovery"]["state"], flush=True)
            if check["source_id"] != sid or check["refresh_status"] != "checked" or check["recovery"]["state"] != "connected":
                raise AssertionError("Shared server did not confirm the loaded thread and queue")
        check_mail(home, chat, member["id"], disable)
    except Exception:
        try:
            items = sources()
            print("Native sources:", len(items), "connected:", [s["connected"] for s in items], flush=True)
            for item in items:
                result = cli.rpc(home, "local_session_recheck", by="user", source_id=item["source_id"])
                print("Native receive diagnostic:", result["diagnostic"]["state"], flush=True)
        except (OSError, RuntimeError, ValueError, KeyError) as error:
            print("Native diagnostics unavailable:", type(error).__name__, flush=True)
        if shell:
            print("Model progress: tools ready, read requested, reply requested, result returned:",
                  chat.tools_ready, bool(chat.read_call), bool(chat.reply_call), chat.returned, flush=True)
            words = (cli.plain_words(line) for line in shell.screen().splitlines())
            cli.diagnostics("terminal", "\n".join(filter(None, words)))
        raise
    finally:
        if trace and opened:
            # After the real sources are listed: a replay registers sessions of its own.
            try:
                report_windows_marks(marks, opened)
                replay_windows_hook(home, project, hooks["UserPromptSubmit"], env)
            except (OSError, ValueError, subprocess.SubprocessError) as error:
                print("Windows hook trace unavailable:", type(error).__name__, flush=True)
        if WINDOWS and runtime == "codex":
            time_windows_codex(binary, proxy, env)
        if shell:
            try:
                shell.keys("\x03")
                time.sleep(0.3)
                shell.keys("\x03")
                time.sleep(1)
            except OSError:
                pass
            shell.sock.close()
        try:
            if runtime == "codex":
                run(program, "app-server", "daemon", "stop")
        finally:
            run(binary, "daemon", "stop")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("runtime", choices=("claude", "codex"))
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--trace-hooks", action="store_true",
                        help="Windows Codex only: report how far each hook gets instead of checking delivery")
    args = parser.parse_args()
    if args.trace_hooks and not (WINDOWS and args.runtime == "codex"):
        parser.error("--trace-hooks is for Codex on Windows")
    if sys.platform == "linux":
        if os.geteuid() == 0 or [name for _, name in socket.if_nameindex()] != ["lo"]:
            parser.error("run unprivileged in a private network namespace with loopback only")
    elif not (cli.DESKTOP and os.environ.get("GITHUB_ACTIONS") == "true"
              and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"):
        parser.error("desktop checks require a GitHub-hosted runner")
    with tempfile.TemporaryDirectory(dir=None if WINDOWS else "/tmp") as tmp, \
            ThreadingHTTPServer(("127.0.0.1", 0), Model) as model:
        model.chat = Conversation(args.runtime)
        threading.Thread(target=model.serve_forever, daemon=True).start()
        try:
            exercise(Path(tmp).resolve(), model, args.binary.resolve(strict=True), model.chat, args.trace_hooks)
        finally:
            model.shutdown()


if __name__ == "__main__":
    main()
