"""Exercise maintenance with a private home and real programs on desktop runners."""

import argparse
import functools
import hashlib
import http.client
import http.server
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import sys
import tempfile
import threading
import time
import zipfile


ROOT = Path(__file__).resolve().parents[2]
WINDOWS = os.name == "nt"
PROGRAM = "cccc.exe" if WINDOWS else "cccc"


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


def publish(directory, binary, version):
    release = directory / "download" / f"v{version}"
    release.mkdir(parents=True)
    package = f"cccc-v{version}-x86_64-pc-windows-msvc"
    archive = release / (package + ".zip")
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED, compresslevel=1) as out:
        out.write(binary, package + "/cccc.exe")
    with archive.open("rb") as body:
        digest = hashlib.file_digest(body, "sha256").hexdigest()
    # The manifest needs all platforms. Only the Windows package is served.
    lines = [f"{digest}  {archive.name}"]
    for platform in ("aarch64-apple-darwin", "x86_64-unknown-linux-gnu"):
        lines.append(f"{'0' * 64}  cccc-v{version}-{platform}.tar.gz")
    (release / "SHA256SUMS").write_text("\n".join(lines) + "\n", encoding="ascii")
    source = (ROOT / "scripts/install.ps1").read_text(encoding="utf8")
    script = source.replace("@CCCC_VERSION@", version).replace("@CCCC_RELEASE_TAG_PREFIX@", "v")
    (release / "install.ps1").write_text(script, encoding="utf8")


def build_pair(binary, root):
    # Only on the disposable runner, after the original release build's tests.
    # Rebuild our crates with a different version, reusing third-party artifacts.
    require(WINDOWS and os.environ.get("GITHUB_ACTIONS") == "true", "requires a Windows Actions checkout")
    previous = subprocess.check_output([binary, "--version"], text=True).strip().split()[1]
    major, minor, patch = previous.partition("-")[0].split(".")
    version = f"{major}.{minor}.{int(patch) + 1}"
    releases = root / "releases"
    publish(releases, binary, previous)
    saved = {}
    try:
        for manifest in (ROOT / "Cargo.toml", ROOT / "Cargo.lock", *ROOT.glob("crates/*/Cargo.toml")):
            original = manifest.read_bytes()
            if manifest.name == "Cargo.lock":
                parts = original.split(b"[[package]]")
                for index, part in enumerate(parts):
                    if part.lstrip().startswith(b'name = "cccc'):
                        parts[index] = part.replace(f'version = "{previous}"'.encode(), f'version = "{version}"'.encode(), 1)
                changed = b"[[package]]".join(parts)
            else:
                prefix = "" if manifest.parent == ROOT else "="
                changed = original.replace(f'version = "{prefix}{previous}"'.encode(), f'version = "{prefix}{version}"'.encode())
            if changed != original:
                saved[manifest] = original
                manifest.write_bytes(changed)
        subprocess.run(["cargo", "build", "--release", "--locked", "-p", "cccc", "--bin", "cccc"], cwd=ROOT, check=True)
        require(subprocess.check_output([binary, "--version"], text=True).strip() == f"cccc {version}", "wrong fixture build")
        publish(releases, binary, version)
    finally:
        for manifest, original in saved.items():
            manifest.write_bytes(original)
    versions(root, previous, version)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("test", choices=("terminal", "windows-update"))
    parser.add_argument("binary", type=Path)
    arguments = parser.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        case = terminal if arguments.test == "terminal" else build_pair
        case(arguments.binary.resolve(), Path(tmp))
