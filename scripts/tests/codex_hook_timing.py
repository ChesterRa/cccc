"""Time the Windows hook with a synthetic event outside the Codex TUI, on a GitHub-hosted runner.

There the original hook timed out after reading its input. Replays took about 18 seconds or
exceeded a 20-second limit. Compare ways to hand the same input to CCCC. "started" is when the
Python reader's script begins and "record" is the last write to the session record. Prints
times, exit codes and byte counts only. Remove this once the cause is known.
"""

import argparse
import base64
import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import managed_cli_turns as cli

LIMIT = 40
READER = """import sys, time
from pathlib import Path
out = Path(sys.argv[1])
(out / "started").write_text(str(time.time()))
(out / "eof").write_text(f"{len(sys.stdin.buffer.read())}")
"""
# What Codex appends to a hook that it runs in PowerShell.
TAIL = "\nif ($?) { exit 0 }\nif ($LASTEXITCODE) { exit $LASTEXITCODE }\nexit 1"


def quote(value):
    return "'" + str(value).replace("'", "''") + "'"


def stamp(path):
    return f"[IO.File]::WriteAllText({quote(path)}, '')\n"


def variants(command, binary, codex_home, reader, out):
    launcher, encoded = command.rsplit(" ", 1)
    script = base64.b64decode(encoded).decode("utf-16-le")
    home = re.search(r"^\$env:CCCC_HOME = [^\n]+\n", script, re.M)
    call = re.search(r"& ([^\n]+ sessions hook [^\n]+)\nexit \$LASTEXITCODE$", script)
    if not home or not call:
        raise ValueError("Unexpected hook")
    call = call.group(1)
    setup = ("$utf8 = [System.Text.UTF8Encoding]::new($false)\n[Console]::InputEncoding = $utf8\n"
             "$OutputEncoding = $utf8\n" + home.group())
    read = "$body = [Console]::In.ReadToEnd()\n" + stamp(out / "read")
    modules = "[IO.File]::WriteAllText(" + quote(out / "modules") + ", ((Get-Module).Name -join ' '))\n"
    leave = "$code = $LASTEXITCODE\n" + stamp(out / "left") + "exit $code"
    start = f"""$p = [Diagnostics.ProcessStartInfo]::new()
$p.FileName = {quote(binary)}
$p.Arguments = 'sessions hook --runtime codex --host-shell-pid ' + $PID + ' --provider-home "' + {quote(codex_home)} + '"'
$p.UseShellExecute = $false
$p.RedirectStandardInput = $true
$child = [Diagnostics.Process]::Start($p)
$bytes = $utf8.GetBytes($body)
$child.StandardInput.BaseStream.Write($bytes, 0, $bytes.Length)
$child.StandardInput.Close()
$child.WaitForExit()
"""

    def codex(line):
        return ["pwsh.exe", "-NoProfile", "-Command", line + TAIL]

    def shell(text):
        return codex(launcher + " " + base64.b64encode(text.encode("utf-16-le")).decode("ascii"))

    return {
        "registered command": codex(command),
        "PowerShell pipeline into CCCC": shell(setup + read + "$body | & " + call + "\n" + leave),
        "CCCC inherits the input": shell(setup + "& " + call + "\n" + leave),
        "PowerShell pipeline into a reader": shell(
            setup + read + f"$body | & {quote(sys.executable)} -IBS {quote(reader)} {quote(out)}\n" + modules + leave),
        "CCCC without the pipeline": shell(
            setup + read + start + stamp(out / "left") + "exit $child.ExitCode"),
        "CCCC without PowerShell": [str(binary), "sessions", "hook", "--runtime", "codex",
                                    "--host-pid", str(os.getpid()), "--provider-home", str(codex_home)],
    }


def measure(label, number, command, home, project, env, out):
    for path in out.iterdir():
        path.unlink()
    session = f"timing-{label.replace(' ', '-').lower()}-{number}"
    event = json.dumps(dict(session_id=session, cwd=str(project), hook_event_name="UserPromptSubmit", prompt="time"))
    record = home / "state/local_sessions" / f"codex%3A{session}.json"
    begin, clock = time.time(), time.monotonic()
    with subprocess.Popen(command, cwd=project, env=env, stdin=subprocess.PIPE, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW) as child:
        try:
            child.communicate(event.encode(), timeout=LIMIT)
            result = child.returncode
        except subprocess.TimeoutExpired:
            result = "timeout"
            try:
                subprocess.run(["taskkill.exe", "/T", "/F", "/PID", str(child.pid)], stdin=subprocess.DEVNULL,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
            finally:
                if child.poll() is None:
                    child.kill()
    total = round(1000 * (time.monotonic() - clock))
    marks = {name: out / name for name in ("read", "started", "eof", "left")} | {"record": record}
    times = ", ".join(f"{name}={round(1000 * (path.stat().st_mtime - begin))}" if path.is_file() else f"{name}=none"
                      for name, path in marks.items())
    size, loaded = ((out / name).read_text() or "none" if (out / name).is_file() else "not measured"
                    for name in ("eof", "modules"))
    print(f"Hook timing {number}, {label}: total={total}, exit={result}, {times}, "
          f"sent={len(event.encode())}, reader bytes={size}, modules loaded={loaded}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--binary", type=Path, required=True)
    binary = parser.parse_args().binary.resolve(strict=True)
    if not (os.name == "nt" and os.environ.get("GITHUB_ACTIONS") == "true"
            and os.environ.get("RUNNER_ENVIRONMENT") == "github-hosted"):
        parser.error("requires a GitHub-hosted Windows runner")
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        root = Path(tmp).resolve()
        project, out, reader = root / "project", root / "marks", root / "reader.py"
        project.mkdir()
        out.mkdir()
        reader.write_text(READER, encoding="utf8")
        env, _ = cli.environment(root, project, "codex", "http://127.0.0.1:9")
        quiet = dict(cwd=project, env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=90, check=True)
        subprocess.run([binary, "daemon", "start"], **quiet)
        try:
            subprocess.run([binary, "sessions", "enable", "--runtime", "codex"], **quiet)
            codex_home = Path(env["CODEX_HOME"])
            hooks = json.loads((codex_home / "hooks.json").read_text(encoding="utf8"))["hooks"]
            command = hooks["UserPromptSubmit"][0]["hooks"][0]["commandWindows"]
            for number in (1, 2):
                for label, line in variants(command, binary, codex_home, reader, out).items():
                    measure(label, number, line, Path(env["CCCC_HOME"]), project, env, out)
        finally:
            subprocess.run([binary, "daemon", "stop"], **quiet)


if __name__ == "__main__":
    main()
