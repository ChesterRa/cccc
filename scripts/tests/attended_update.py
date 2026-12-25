"""Exercise maintenance with a private home and real programs on desktop runners."""

import argparse
import contextlib
import functools
import hashlib
import http.client
import http.server
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import subprocess
import sys
import tarfile
import tempfile
import threading
import time
import zipfile


ROOT = Path(__file__).resolve().parents[2]
WINDOWS = os.name == "nt"
PROGRAM = "cccc.exe" if WINDOWS else "cccc"
INSTALLER = "install.ps1" if WINDOWS else "install.sh"
RELEASES = "https://github.com/ChesterRa/cccc/releases"
INDEX = "https://chesterra.github.io/cccc/releases.json"
COMMAND_TIMEOUT = 600
ARCHIVES = {
    "win32": "x86_64-pc-windows-msvc.zip",
    "darwin": "aarch64-apple-darwin.tar.gz",
    "linux": "x86_64-unknown-linux-gnu.tar.gz",
}


def wait(label, read, timeout=60):
    deadline = time.monotonic() + timeout
    while True:
        try:
            if result := read():
                return result
        except (OSError, http.client.HTTPException, json.JSONDecodeError):
            pass  # The daemon address and Web listener change during startup.
        if time.monotonic() >= deadline:
            raise TimeoutError(label)
        time.sleep(0.1)


def require(condition, message):
    if not condition:
        raise AssertionError(message)


def environment(root):
    keys = ("PATH", "SystemRoot", "SystemDrive", "ComSpec", "PATHEXT", "ProgramFiles", "PROGRAMDATA", "WINDIR")
    env = {key: os.environ[key] for key in keys if key in os.environ}
    for key in ("HOME", "TEMP", "CCCC_HOME"):
        directory = root / key
        directory.mkdir()
        env[key] = str(directory)
    # Windows reports no home directory while these folders are missing.
    for key, name in (("APPDATA", "Roaming"), ("LOCALAPPDATA", "Local")):
        directory = Path(env["HOME"]) / "AppData" / name
        directory.mkdir(parents=True)
        env[key] = str(directory)
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
        port = probe.getsockname()[1]
    return dict(env, USERPROFILE=env["HOME"], TMP=env["TEMP"], TMPDIR=env["TEMP"], TERM="xterm-256color",
                LANG="en_US.UTF-8", CCCC_WEB_HOST="127.0.0.1", CCCC_WEB_PORT=str(port),
                CCCC_DAEMON_TRANSPORT="tcp", CCCC_DAEMON_HOST="127.0.0.1", CCCC_DAEMON_PORT="0")


class Host:
    def __init__(self, binary, work, env):
        self.binary = binary
        self.home = Path(env["CCCC_HOME"])
        self.work = work
        self.port = int(env["CCCC_WEB_PORT"])
        self.options = dict(env=env, cwd=work, stdin=subprocess.DEVNULL)
        self.process = None

    def web(self, route, body=None):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=180)
        try:
            headers = {"Content-Type": "application/json", "Origin": f"http://127.0.0.1:{self.port}"}
            conn.request("GET" if body is None else "POST", "/api/v1/update/" + route,
                         None if body is None else json.dumps(body), headers)
            row = json.loads(conn.getresponse().read())
            require(row.get("ok"), f"update/{route}: {row.get('error', {}).get('code')}")
            return row["result"]
        finally:
            conn.close()

    def request(self, op, **args):
        address = json.loads((self.home / "daemon/ccccd.addr.json").read_text(encoding="utf8"))
        require(address["transport"] == "tcp" and address["host"] == "127.0.0.1", "unexpected daemon address")
        sock = socket.create_connection(("127.0.0.1", address["port"]), timeout=20)
        try:
            sock.sendall(json.dumps(dict(v=1, op=op, args=args)).encode() + b"\n")
            with sock.makefile("rb", buffering=0) as stream:
                reply = json.loads(stream.readline())
            require(reply["ok"], f"{op}: {reply.get('error', {}).get('code')}")
            if op == "group_terminal_attach":
                require(reply["result"]["terminal_writable"], "terminal is read only")
                return sock.detach()
            return reply["result"]
        finally:
            sock.close()

    def start(self):
        self.process = subprocess.Popen([self.binary, "--headless"], **self.options)

        def ready():
            require(self.process.poll() is None, "Web host exited")
            self.web("status")
            return self.request("ping")

        return wait("Web host startup", ready)

    def group(self):
        group = self.request("group_create", title="Desktop update", by="user")["group"]["group_id"]
        self.request("attach", group_id=group, path=str(self.work), by="user")
        return group

    def stop(self, keep=False):
        args = [self.binary, "daemon", "stop"]
        if keep:
            args.append("--keep-agents")
        try:
            result = json.loads(subprocess.check_output(args, **self.options, timeout=80))
            require(self.process.wait(timeout=40) == 0, "Web host failed on shutdown")
            receipt = result["receipt"]
            mode = "preserve_agents" if keep else "stop"
            require(receipt["request_id"] == result["request_id"] and receipt["mode"] == result["mode"] == mode
                    and not receipt["unconfirmed"] and not receipt["unconfirmed_group_terminals"], "unconfirmed stop")
            return receipt
        finally:
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait()


def exchange(host, target, command, expected):
    fd = host.request("group_terminal_attach", by="user", takeover=True, bootstrap="snapshot_v1", **target)
    with socket.socket(fileno=fd) as sock:
        sock.settimeout(15)
        data = (command + "\r").encode()
        sock.sendall(len(data).to_bytes(4, "big") + data)
        output = bytearray()
        while expected.encode() not in output:
            chunk = sock.recv(65536)
            require(chunk and len(output) < 1024 * 1024, "missing shell output")
            output.extend(chunk)
        return output


def terminal(binary, root):
    host = Host(binary, root, environment(root))
    try:
        before = host.start()
        group = host.group()
        terminal = host.request("group_terminal_start", group_id=group, by="user", cols=120, rows=36)
        target = dict(group_id=group, generation=terminal["generation"])
        nonce = secrets.token_hex(8)
        # Split markers so echoing the command cannot satisfy a check.
        exchange(host, target, f"saved={nonce}; echo $$ > pid; echo run'ning'; "
                 "while test ! -f resume; do sleep 0.1; done; echo gap-'done'; touch finished", "running")
        pid = (root / "pid").read_text().strip()
        kept = host.stop(keep=True)
        entry, = kept["retained_group_terminals"]
        require(kept["daemon_pid"] == before["pid"] and entry["generation"] == target["generation"]
                and entry["group_id"] == group and entry["owner_id"], "wrong retained terminal")
        (root / "resume").touch()
        wait("command while CCCC stopped", (root / "finished").exists)
        after = host.start()
        require(after["pid"] != before["pid"] and after["retained_group_terminals"] == [entry], "takeover failed")
        seen = exchange(host, target, 'echo resumed-"$saved"-$$', f"resumed-{nonce}-{pid}")
        require(b"gap-done" in seen, "missing output from the shutdown interval")
        stopped = host.stop()
        require(stopped["stopped_group_terminals"] == [entry], "ordinary stop lost the shell")
        print("Same shell, output replayed, input accepted and ordinary stop confirmed")
    finally:
        if host.process and host.process.poll() is None:
            host.stop()


# A separate socket proves which member is still responding, independently
# of what the new Web host reports. Each launch makes just one connection.
MEMBER = """
import socket, sys
with socket.create_connection(("127.0.0.1", int(sys.argv[1]))) as conn:
    while block := conn.recv(256):
        conn.sendall(block)
"""


def probe(conn):
    nonce = secrets.token_bytes(16)
    conn.sendall(nonce)
    with conn.makefile("rb") as reply:
        require(reply.read(len(nonce)) == nonce, "member did not respond")


def disconnected(conn):
    try:
        require(not conn.recv(1), "member remained connected")
    except ConnectionResetError:
        pass


def update(root, url, previous, version, mode):
    work = root / "work"
    work.mkdir(parents=True)
    env = environment(root)
    folder = root / "installed 临时"
    env.update(CCCC_INSTALL_DIR=str(folder), CCCC_VERSION=previous, CCCC_NO_MODIFY_PATH="1",
               CCCC_RELEASE_BASE_URL=url, CCCC_RELEASE_TAG_PREFIX="v")
    command = (["powershell.exe", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File",
                ROOT / "scripts/install.ps1"] if WINDOWS else ["sh", ROOT / "scripts/install.sh"])
    subprocess.run(command, env=env, cwd=work, check=True, timeout=180)
    del env["CCCC_VERSION"]
    host = Host(folder / PROGRAM, work, env)
    keep = mode == "keep"
    try:
        before = host.start()
        status = host.web("status")
        require(status["in_place"] and status["status"]["current"] == previous, "not a standalone installation")
        group = host.group()
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            listener.settimeout(45)
            host.request("actor_add", group_id=group, by="user", actor_id="testagent", runtime="custom",
                         command=[sys.executable, "-I", "-c", MEMBER, str(listener.getsockname()[1])])
            host.request("group_start", group_id=group, by="user")
            conn, _ = listener.accept()
            conn.settimeout(15)
            with conn:
                probe(conn)
                print(f"Web {mode} from {previous} to {version}")
                start = host.web("start", dict(source="release", version=version, mode=mode))
                require(start["accepted"], "update refused")

                def returned():
                    require(host.process.poll() is None, "the original foreground program exited")
                    status = host.web("status")["status"]
                    last = status.get("last")
                    if last and last["transaction"] == start["transaction"]:
                        require(last["result"] == "installed" and status["current"] == version, "update failed")
                        if last["agents"]["state"] != "observing":
                            return last["agents"]

                seen = wait("Web update on original port", returned, 150)
                after = host.request("ping")
                require(before["version"] == previous and after["version"] == version, "daemon did not change version")
                if WINDOWS:
                    require(after["pid"] != before["pid"], "daemon was not replaced")
                kind = "reattached" if keep else "restarted"
                require(seen["state"] == "observed", f"observation: {seen['state']}")
                for key in ("reattached", "restarted", "not_back", "unconfirmed"):
                    members = [(row["group_id"], row["actor_id"]) for row in seen[key]]
                    require(members == ([(group, "testagent")] if key == kind else []), f"wrong list: {key}")
                if keep:
                    probe(conn)
                    host.stop()
                    disconnected(conn)
                else:
                    disconnected(conn)
                    with listener.accept()[0] as replacement:
                        replacement.settimeout(15)
                        probe(replacement)
                        host.stop()
                        disconnected(replacement)
                require(not (host.home / "update/active.json").exists(), "active update left")
                require(not (folder / ".cccc-install.lock.txn").exists(), "installer claim left")
                print(f"Verified {kind} and ordinary shutdown")
    finally:
        if host.process and host.process.poll() is None:
            host.stop()


def versions(root, previous, version):
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), functools.partial(
            http.server.SimpleHTTPRequestHandler, directory=str(root / "releases"))) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            for mode in ("restart", "keep"):
                update(root / mode, f"http://127.0.0.1:{server.server_port}", previous, version, mode)
        finally:
            server.shutdown()


def digest(path):
    result = hashlib.sha256()
    with path.open("rb") as body:
        for block in iter(lambda: body.read(1024 * 1024), b""):
            result.update(block)
    return result.hexdigest()


def publish(directory, binary, version):
    release = directory / "download" / f"v{version}"
    release.mkdir(parents=True)
    name = f"cccc-v{version}-"
    archive = release / (name + ARCHIVES[sys.platform])
    if WINDOWS:
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as out:
            out.write(binary, archive.stem + "/cccc.exe")
    else:
        with tarfile.open(archive, "w:gz", compresslevel=1) as out:
            out.add(binary, archive.name.removesuffix(".tar.gz") + "/cccc")
    # Each desktop installer checks the full list but downloads only its own archive.
    lines = [f"{digest(archive) if platform == sys.platform else '0' * 64}  {name}{suffix}"
             for platform, suffix in ARCHIVES.items()]
    (release / "SHA256SUMS").write_text("\n".join(lines) + "\n", encoding="ascii")
    source = (ROOT / "scripts" / INSTALLER).read_text(encoding="utf8")
    script = source.replace("@CCCC_VERSION@", version).replace("@CCCC_RELEASE_TAG_PREFIX@", "v")
    (release / INSTALLER).write_text(script, encoding="utf8")
    return release / INSTALLER


def number(version):
    return [int(part) for part in version.partition("-")[0].split(".")]


def latest_release():
    page = subprocess.check_output(["curl", "-fsSLI", "--retry", "3", "-o", os.devnull, "-w", "%{url_effective}",
                                    RELEASES + "/latest"], text=True, timeout=60)
    return page.rpartition("/tag/v")[2]


def restorable(check):
    """The published versions this program restores without being asked."""
    listed = check["restores"]
    latest = latest_release()
    # The latest release is always tried, so raising the version cannot forget it.
    require(listed and listed == sorted(set(listed), key=number) and number(listed[-1]) < number(check["version"])
            and (latest == listed[-1] or number(latest) >= number(check["version"])),
            f"unexpected list {listed}; the latest release is {latest}")
    # Each version takes minutes on the Windows runner: the oldest and newest there.
    return list(dict.fromkeys((listed[0], listed[-1]))) if WINDOWS else listed


def previous_program(root, previous):
    archive = root / f"cccc-v{previous}-{ARCHIVES[sys.platform]}"
    sums = root / "SHA256SUMS"
    for file in (archive, sums):
        url = f"{RELEASES}/download/v{previous}/{file.name}"
        subprocess.run(["curl", "-fsSL", "--retry", "3", "-o", file, url], check=True, timeout=180)
    require(f"{digest(archive)}  {archive.name}" in sums.read_text(encoding="ascii").splitlines(),
            "previous release checksum mismatch")
    old = root / PROGRAM
    if WINDOWS:
        with zipfile.ZipFile(archive) as package, package.open(archive.stem + "/cccc.exe") as src:
            with old.open("wb") as dst:
                shutil.copyfileobj(src, dst)
    else:
        with tarfile.open(archive) as package, old.open("wb") as dst:
            shutil.copyfileobj(package.extractfile(archive.name.removesuffix(".tar.gz") + "/cccc"), dst)
        old.chmod(0o755)
    return old


# Pause the test copy of the installer only after the old Web host has
# closed. Hold its port through the candidate's first start, then free it.
# Count actual installer calls independently of the last update record.
TRACE = r"""
[IO.File]::AppendAllText("$env:CCCC_HOME/phases", $env:CCCC_INSTALL_PHASE + [Environment]::NewLine)
if ($env:CCCC_INSTALL_PHASE -eq "apply") {
    while (-not (Test-Path -LiteralPath "$env:CCCC_HOME/occupied")) { Start-Sleep -Milliseconds 50 }
}
""" if WINDOWS else r"""
echo "$CCCC_INSTALL_PHASE" >> "$CCCC_HOME/phases"
if [ "$CCCC_INSTALL_PHASE" = apply ]; then
    while [ ! -e "$CCCC_HOME/occupied" ]; do sleep 0.05; done
fi
"""


def write_work(host):
    group = host.group()
    host.request("actor_add", group_id=group, actor_id="reader", runtime="custom", command=["reader"], by="user")
    host.request("send", group_id=group, to=["reader"], message_mode="mail", text="message to keep", by="user")
    host.request("context_sync", group_id=group, ops=[{"op": "task.create", "title": "task to keep"}], by="user")
    return group


def require_work(host, group):
    require(host.request("group_show", group_id=group)["group"]["title"] == "Desktop update", "Group not readable")
    history = host.request("message_history", group_id=group, actor_id="reader", limit=20, by="user")
    require([row["data"]["text"] for row in history["messages"]] == ["message to keep"], "message not readable")
    tasks = host.request("context_get", group_id=group, by="user")["coordination"]["tasks"]
    require([task["title"] for task in tasks] == ["task to keep"], "task not readable")


def release_case(root, url, old, previous, binary, version, interrupt):
    root.mkdir()
    env = environment(root)
    folder = root / "installed"
    folder.mkdir()
    shutil.copy(old, folder / PROGRAM)
    (folder / ".cccc-standalone").write_text("standalone-v1\n", encoding="ascii")
    env.update(CCCC_INSTALL_DIR=str(folder), CCCC_RELEASE_BASE_URL=url, CCCC_RELEASE_TAG_PREFIX="v")
    host = Host(folder / PROGRAM, root, env)
    updates = host.home / "update"
    active = updates / "active.json"
    phases = host.home / "phases"
    try:
        require(host.start()["version"] == previous and host.web("status")["in_place"], "previous host")
        group = write_work(host)
        require_work(host, group)
        start = host.web("start", dict(source="release", version=version, mode="restart"))
        require(start["accepted"], "update refused")
        txn = start["transaction"]
        if interrupt:
            wait("installer apply", lambda: phases.exists() and "apply" in phases.read_text())
            with socket.socket() as blocker:
                blocker.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
                blocker.bind(("127.0.0.1", host.port))
                blocker.listen()
                (host.home / "occupied").touch()
                require(host.process.wait(timeout=90) != 0, "candidate should fail before listening")
            record = updates / txn
            relay = json.loads((record / "relay.json").read_text(encoding="utf8"))
            require(relay["outcome"]["state"] == "applied" and not (record / "served").exists(),
                    "did not interrupt an applied update before serving")
            require(active.exists() and digest(host.binary) == digest(binary), "candidate not installed")
            host.start()

        def finished():
            require(host.process.poll() is None, "host exited during update")
            status = host.web("status")["status"]
            last = status.get("last")
            if last and last["transaction"] == txn:
                require(last["result"] == ("undone" if interrupt else "installed"), "wrong update result")
                return status["current"]

        expected = previous if interrupt else version
        require(wait("update result", finished, 150) == host.request("ping")["version"] == expected,
                "wrong Web or daemon version")
        require(digest(host.binary) == digest(old if interrupt else binary), "wrong installed program")
        require(not active.exists() and not (updates / txn).exists(), "transaction not cleared")
        require_work(host, group)
        host.stop()
        if interrupt:
            require(phases.read_text().splitlines() == ["prepare", "apply", "abort"], "expected one rollback")
            print(f"Ordinary startup restored {previous} once after {version} failed before listening", flush=True)
        else:
            print(f"Normal update from {previous} to {version} confirmed", flush=True)
    finally:
        (host.home / "occupied").touch()
        if host.process and host.process.poll() is None:
            host.stop()


def recovery(binary, root):
    check = json.loads(subprocess.check_output([binary, "update", "--self-check"], text=True))
    version = check["version"]
    installer = publish(root / "releases", binary, version)
    script = installer.read_text(encoding="utf8")
    marker = "# CCCC_INSTALL_PHASE_API=1"
    require(script.count(marker) == 1, "missing phase API marker")
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(root / "releases"))
    with http.server.ThreadingHTTPServer(("127.0.0.1", 0), handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}"
        try:
            for previous in restorable(check):
                work = root / previous
                work.mkdir()
                old = previous_program(work, previous)
                installer.write_text(script, encoding="utf8")
                release_case(work / "normal", url, old, previous, binary, version, False)
                installer.write_text(script.replace(marker, marker + "\n" + TRACE), encoding="utf8")
                release_case(work / "interrupted", url, old, previous, binary, version, True)
        finally:
            server.shutdown()


def program_version(binary):
    return subprocess.check_output([binary, "--version"], text=True).split()[1]


@contextlib.contextmanager
def source_version(current, version):
    """Give our crates another version, so that a rebuild reuses third-party artifacts."""
    saved = {}
    try:
        for manifest in (ROOT / "Cargo.toml", ROOT / "Cargo.lock", *ROOT.glob("crates/*/Cargo.toml")):
            original = manifest.read_bytes()
            if manifest.name == "Cargo.lock":
                parts = original.split(b"[[package]]")
                for index, part in enumerate(parts):
                    if part.lstrip().startswith(b'name = "cccc'):
                        parts[index] = part.replace(f'version = "{current}"'.encode(), f'version = "{version}"'.encode(), 1)
                changed = b"[[package]]".join(parts)
            else:
                prefix = "" if manifest.parent == ROOT else "="
                changed = original.replace(f'version = "{prefix}{current}"'.encode(), f'version = "{prefix}{version}"'.encode())
            if changed != original:
                saved[manifest] = original
                manifest.write_bytes(changed)
        yield
    finally:
        for manifest, original in saved.items():
            manifest.write_bytes(original)


def command(binary, root):
    """Update to the published release before first launch and while CCCC is running.

    The binary must be older than that release. On Actions this source is built as such a version."""
    index = subprocess.check_output(["curl", "-fsSL", "--retry", "3", INDEX], text=True, timeout=60)
    latest = json.loads(index)["channels"]["stable"]
    if os.environ.get("GITHUB_ACTIONS") == "true":
        manifest = (ROOT / "Cargo.toml").read_text(encoding="utf8")
        current = manifest.partition('\nversion = "')[2].partition('"')[0]
        major, minor, patch = number(latest)
        with source_version(current, f"{major}.{minor}.{patch - 1}"):
            subprocess.run(["cargo", "build", "--locked", "-p", "cccc", "--bin", "cccc"], cwd=ROOT, check=True)
    previous = program_version(binary)
    require(number(previous) < number(latest), f"{previous} is not older than the release {latest}")
    for case in ("keep", "stop", "daemon", "fresh"):
        command_case(root / case, binary, previous, latest, case)


def update_before_first_launch(host, latest):
    log = host.work / "update.log"
    folder = host.binary.parent
    original = host.binary.stat()
    deadline = time.monotonic() + COMMAND_TIMEOUT

    def installed():
        # The Windows CLI hands off to PowerShell and exits. Do not launch
        # the old executable while the installer is trying to replace it.
        if WINDOWS and (os.path.samestat(original, host.binary.stat()) or (folder / ".cccc-install.lock").exists()):
            return False
        result = subprocess.run([host.binary, "--version"], **host.options, capture_output=True,
                                timeout=max(1, deadline - time.monotonic()))
        return result.returncode == 0 and result.stdout.strip() == f"cccc {latest}".encode()

    require(not host.home.exists(), "the fixture already initialized CCCC_HOME")
    try:
        with log.open("wb") as output:
            subprocess.run([host.binary, "update"], **host.options, stdout=output, stderr=subprocess.STDOUT,
                           check=True, timeout=COMMAND_TIMEOUT)
        wait(f"installed CCCC {latest} before first launch", installed, deadline - time.monotonic())
        require((folder / ".cccc-standalone").read_text().strip() == "standalone-v1", "lost installer ownership")
        require(host.start()["version"] == latest, "first launch ran the wrong daemon")
        host.stop()
    except Exception:
        print(log.read_text(encoding="utf8", errors="replace"), flush=True)
        raise


def command_case(root, binary, previous, latest, case):
    root.mkdir()
    env = environment(root)
    folder = root / "installed 临时"
    folder.mkdir()
    program = folder / PROGRAM
    shutil.copy2(binary, program)
    (folder / ".cccc-standalone").write_text("standalone-v1\n", encoding="ascii")
    env["CCCC_NO_MODIFY_PATH"] = "1"
    if case == "fresh":
        env["CCCC_HOME"] = str(root / "never-started")
    host = Host(program, root, env)
    started = False  # a daemon without the foreground program
    try:
        if case == "fresh":
            start = time.monotonic()
            update_before_first_launch(host, latest)
            print(f"Verified the fresh case from {previous} to {latest} in {time.monotonic() - start:.1f}s", flush=True)
            return
        if case == "daemon":
            started = True
            subprocess.run([program, "daemon", "start"], check=True, timeout=60, **host.options)
        else:
            host.start()
        before = host.request("ping")
        require(before["version"] == previous, "wrong first version")
        group = host.group()
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            listener.settimeout(45)
            host.request("actor_add", group_id=group, by="user", actor_id="testagent", runtime="custom",
                         command=[sys.executable, "-I", "-c", MEMBER, str(listener.getsockname()[1])])
            host.request("group_start", group_id=group, by="user")
            conn, _ = listener.accept()
            conn.settimeout(15)
            with conn:
                probe(conn)
                arguments = ["update"] + (["--stop-agents"] if case == "stop" else [])
                result = subprocess.run([program, *arguments], capture_output=True, text=True, encoding="utf8",
                                        timeout=COMMAND_TIMEOUT, check=False, **host.options)
                print(f"$ cccc {' '.join(arguments)} -> {result.returncode}\n{result.stdout}{result.stderr}", flush=True)
                after = host.request("ping")
                if case == "daemon":
                    require(result.returncode != 0 and "The update did not start" in result.stderr, "update was not refused")
                    require(after == {**before, "ts": after["ts"]}, "daemon changed")
                    probe(conn)
                else:
                    require(result.returncode == 0, "update failed")
                    require(number(after["version"]) > number(previous), "daemon did not change version")
                    require(program_version(program) == after["version"], "wrong installed program")
                    require(host.process.poll() is None, "the original foreground program exited")
                    require(host.web("status")["status"]["current"] == after["version"], "Web did not come back")
                    if case == "keep":
                        require("Kept running" in result.stdout, "agent not reported as kept")
                        probe(conn)
                    else:
                        disconnected(conn)
                        conn = listener.accept()[0]
                        conn.settimeout(15)
                        probe(conn)
                if case == "daemon":
                    subprocess.run([program, "daemon", "stop"], check=True, timeout=90, **host.options)
                    started = False
                else:
                    host.stop()
                disconnected(conn)
                conn.close()
        print(f"Verified the {case} case", flush=True)
    finally:
        if started:
            subprocess.run([program, "daemon", "stop"], check=False, timeout=90, **host.options)
        if host.process and host.process.poll() is None:
            host.stop()


def build_pair(binary, root):
    # Only on the disposable runner, after the original release build's tests.
    # Rebuild our crates with a different version, reusing third-party artifacts.
    require(WINDOWS and os.environ.get("GITHUB_ACTIONS") == "true", "requires a Windows Actions checkout")
    previous = program_version(binary)
    major, minor, patch = previous.partition("-")[0].split(".")
    version = f"{major}.{minor}.{int(patch) + 1}"
    releases = root / "releases"
    publish(releases, binary, previous)
    with source_version(previous, version):
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "cccc", "--bin", "cccc"], cwd=ROOT, check=True)
        require(program_version(binary) == version, "wrong fixture build")
        publish(releases, binary, version)
    versions(root, previous, version)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    cases = {"terminal": terminal, "windows-update": build_pair, "release-recovery": recovery, "command": command}
    parser.add_argument("test", choices=cases)
    parser.add_argument("binary", type=Path)
    arguments = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        cases[arguments.test](arguments.binary.resolve(), Path(tmp).resolve())
