"""Before publishing, check the main workflows for the release commit."""

from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import time

# Names in the Actions jobs API include the matrix values, in declaration order.
# The workflow contract test checks these against both workflow files.
REQUIRED = {
    "ci.yml": {
        "quality", "web", "package", "windows-smoke", "tui-macos-smoke", "rust-linux", "ci-required",
    },
    "nightly.yml": {
        "web-bundle", "rust-dist", "browser-surface",
        "windows-installer (windows-2022)",
        "windows-installer (windows-2025)",
        "update-command (ubuntu-latest, python3, target/debug/cccc)",
        "update-command (macos-15, python3, target/debug/cccc)",
        "update-command (windows-2025, python, target/debug/cccc.exe)",
    },
}
# Main and the tag may be pushed together. The candidate is then ready after 24 to 31
# minutes, while Nightly has taken up to 70.
WAIT_SECONDS = 75 * 60


def api(path: str) -> dict:
    response = subprocess.run(
        ["gh", "api", path], check=True, stdout=subprocess.PIPE, timeout=30
    )
    return json.loads(response.stdout)


def latest(repo: str, sha: str, workflow: str) -> dict:
    page = api(f"repos/{repo}/actions/workflows/{workflow}/runs?branch=main&head_sha={sha}&per_page=100")
    if page["total_count"] != len(page["workflow_runs"]):
        raise ValueError(f"{workflow}: incomplete run list for {sha}")
    runs = [
        run for run in page["workflow_runs"]
        if run["event"] in {"push", "workflow_dispatch"}
        and run["path"] == f".github/workflows/{workflow}"
        and run["head_sha"] == sha and run["head_branch"] == "main"
        and run["repository"]["full_name"] == repo
        and (run.get("head_repository") or {}).get("full_name") == repo
    ]
    if not runs:
        raise ValueError(
            f"No main push or manual run of {workflow} for {sha}. "
            f"If main is still at this commit, run https://github.com/{repo}/actions/workflows/{workflow} on main."
        )
    return max(runs, key=lambda run: run["run_number"])


def check_jobs(repo: str, sha: str, workflow: str, run: dict) -> None:
    # GitHub's latest set retains the successful jobs not selected for a partial rerun.
    page = api(f"repos/{repo}/actions/runs/{run['id']}/jobs?filter=latest&per_page=100")
    jobs = page["jobs"]
    if len(jobs) != page["total_count"] or len({job["name"] for job in jobs}) != len(jobs):
        raise ValueError(f"{workflow}: incomplete or duplicate job results")
    for job in jobs:
        if job["head_sha"] != sha or job["run_id"] != run["id"] or job["run_attempt"] > run["run_attempt"]:
            raise ValueError(f"{workflow}: job does not match the selected run")
    passed = {job["name"] for job in jobs if job["status"] == "completed" and job["conclusion"] == "success"}
    missing = REQUIRED[workflow] - passed
    if missing:
        raise ValueError(f"{workflow}: missing or unsuccessful jobs: {', '.join(sorted(missing))}")
    if max(job["run_attempt"] for job in jobs) != run["run_attempt"]:
        raise ValueError(f"{workflow}: jobs for the latest attempt are not available")


def checks_passed(repo: str, sha: str) -> bool:
    # Recheck both workflows after waiting. A new run may have superseded a success.
    runs = {}
    for workflow in REQUIRED:
        run = latest(repo, sha, workflow)
        url = f"https://github.com/{repo}/actions/runs/{run['id']}"
        print(f"{workflow} {sha} {url} attempt {run['run_attempt']}: "
              f"{run['conclusion'] or run['status']}", flush=True)
        if run["status"] == "completed" and run["conclusion"] != "success":
            raise ValueError(f"{workflow} did not pass. Inspect {url} before retrying.")
        runs[workflow] = run
    if any(run["status"] != "completed" for run in runs.values()):
        return False
    for workflow, run in runs.items():
        check_jobs(repo, sha, workflow, run)
    return True


def wait_for_checks(repo: str, sha: str, *, no_wait: bool = False) -> None:
    deadline = time.monotonic() + WAIT_SECONDS
    while True:
        try:
            if checks_passed(repo, sha):
                return
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            if no_wait:
                raise
            print(f"Could not read GitHub Actions ({type(error).__name__}).", flush=True)
        if no_wait:
            raise ValueError("Checks are still running. Wait for both to pass before retrying publication.")
        remaining = deadline - time.monotonic()
        if remaining <= 0:
            raise ValueError("Timed out waiting for CI and Nightly. Check the runs above.")
        time.sleep(min(60, remaining))


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--no-wait", action="store_true", help="Only check the current results")
    args = parser.parse_args()
    try:
        wait_for_checks(os.environ["GITHUB_REPOSITORY"], os.environ["GITHUB_SHA"], no_wait=args.no_wait)
    except (ValueError, KeyError, OSError, subprocess.SubprocessError) as error:
        sys.exit(
            f"Publication blocked: {error}\n"
            "Once both main workflows pass for this commit, open this Release CCCC run "
            "and re-run failed jobs. If the code needs fixing, release a new version."
        )
