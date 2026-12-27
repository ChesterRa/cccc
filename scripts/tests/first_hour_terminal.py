"""Verify command discovery in the fresh shell opened by the First hour workflow."""

import os
import shutil
import subprocess
import sys
from pathlib import Path


def installed(command: str, directory: Path) -> str:
    found = shutil.which(command)
    if not found:
        raise SystemExit(
            f"{command} was installed in {directory} but is missing from the new terminal's PATH"
        )
    if not directory.is_dir() or not Path(found).parent.samefile(directory):
        raise SystemExit(
            f"Expected {command} in {directory}, but the new terminal found {found}"
        )
    print(f"{command} on PATH: {found}", flush=True)
    return found


def main() -> None:
    agent = os.environ["WALK_AGENT"]
    prefix = Path(os.environ["WALK_PREFIX"])
    if sys.platform == "win32":
        directory = Path(os.environ["LOCALAPPDATA"]) / "CCCC" / "bin"
        browser = "msedge"
    else:
        directory = Path.home() / ".local" / "bin"
        prefix = prefix / "bin"
        browser = "webkit"

    cccc = installed("cccc", directory)
    # Starting Codex even to ask its version can populate the empty home the walk needs.
    installed(agent, prefix)
    subprocess.run([cccc, "--version"], check=True)
    walk = Path(__file__).with_name("first_hour.py")
    out = Path(os.environ["RUNNER_TEMP"]) / "first-hour"
    args = ["--agent", agent, "--browser", browser, "--out", str(out)]
    subprocess.run([sys.executable, "-IBu", str(walk), *args], check=True)


if __name__ == "__main__":
    main()
