from __future__ import annotations

import subprocess
from unittest.mock import Mock

import pytest

from scripts import check_release_runs as gate

REPO = "owner/cccc"
SHA = "a" * 40


def run(workflow="ci.yml", **changes):
    source = {"full_name": REPO}
    return {
        "id": 7 if workflow == "ci.yml" else 8,
        "run_number": 2, "run_attempt": 1,
        "event": "push", "path": f".github/workflows/{workflow}",
        "head_branch": "main", "head_sha": SHA,
        "repository": source, "head_repository": source,
        "status": "completed", "conclusion": "success",
        **changes,
    }


def runs(*records):
    return {"total_count": len(records), "workflow_runs": records}


def jobs(workflow):
    items = [
        {"name": name, "status": "completed", "conclusion": "success",
         "head_sha": SHA, "run_id": run(workflow)["id"], "run_attempt": 1}
        for name in sorted(gate.REQUIRED[workflow])
    ]
    if workflow == "nightly.yml":
        items.append({**items[0], "name": "notify-failure", "conclusion": "skipped"})
    return {"total_count": len(items), "jobs": items}


def test_wait_for_exact_manual_run_after_a_failed_push(monkeypatch):
    current = run("nightly.yml", event="workflow_dispatch", status="in_progress", conclusion=None)
    old = run("nightly.yml", run_number=1, id=4, conclusion="failure")
    api = Mock(side_effect=[
        runs(run()), runs(current, old),
        runs(run()), runs(old, run("nightly.yml", event="workflow_dispatch")),
        jobs("ci.yml"), jobs("nightly.yml"),
    ])
    monkeypatch.setattr(gate, "api", api)
    sleep = Mock()
    monkeypatch.setattr(gate.time, "sleep", sleep)
    gate.wait_for_checks(REPO, SHA)
    sleep.assert_called_once_with(60)
    assert all(f"branch=main&head_sha={SHA}" in call.args[0] for call in api.call_args_list[:4])
    assert "/runs/8/jobs?filter=latest" in api.call_args_list[-1].args[0]


@pytest.mark.parametrize("changes", [
    {"event": "pull_request"}, {"event": "schedule"}, {"head_branch": "rust"},
    {"head_sha": "b" * 40}, {"path": ".github/workflows/other.yml"},
    {"head_repository": {"full_name": "fork/cccc"}}, {"repository": {"full_name": "fork/cccc"}},
])
def test_unrelated_success_is_not_evidence(monkeypatch, changes):
    monkeypatch.setattr(gate, "api", lambda _: runs(run(**changes)))
    with pytest.raises(ValueError, match="No main"):
        gate.wait_for_checks(REPO, SHA)


@pytest.mark.parametrize("conclusion", ["failure", "cancelled", "timed_out", "skipped", None])
def test_does_not_fall_back_to_old_success(monkeypatch, conclusion):
    api = Mock(side_effect=[runs(run(run_number=1), run(conclusion=conclusion)), runs(run("nightly.yml"))])
    monkeypatch.setattr(gate, "api", api)
    with pytest.raises(ValueError, match="ci.yml did not pass"):
        gate.wait_for_checks(REPO, SHA)


@pytest.mark.parametrize("change", [
    {"name": "renamed"}, {"status": "in_progress"}, {"conclusion": "skipped"},
    {"conclusion": "failure"}, {"head_sha": "b" * 40}, {"run_id": 12}, {"run_attempt": 3},
])
def test_successful_workflow_cannot_hide_a_missing_or_wrong_job(monkeypatch, change):
    page = jobs("nightly.yml")
    next(j for j in page["jobs"] if j["name"].startswith("update-command (windows")).update(change)
    monkeypatch.setattr(gate, "api", lambda _: page)
    with pytest.raises(ValueError):
        gate.check_jobs(REPO, SHA, "nightly.yml", run("nightly.yml"))


def test_only_github_latest_set_includes_partial_rerun(monkeypatch):
    page = jobs("ci.yml")
    monkeypatch.setattr(gate, "api", lambda _: page)
    with pytest.raises(ValueError, match="latest attempt"):
        gate.check_jobs(REPO, SHA, "ci.yml", run(run_attempt=2))
    page["jobs"][0]["run_attempt"] = 2
    gate.check_jobs(REPO, SHA, "ci.yml", run(run_attempt=2))
    page["jobs"].pop()
    with pytest.raises(ValueError, match="incomplete"):
        gate.check_jobs(REPO, SHA, "ci.yml", run(run_attempt=2))


def test_superseded_success_during_wait_is_not_reused(monkeypatch):
    pending = run("nightly.yml", status="queued", conclusion=None)
    api = Mock(side_effect=[runs(run()), runs(pending), runs(run(conclusion="failure")), runs(run("nightly.yml"))])
    monkeypatch.setattr(gate, "api", api)
    monkeypatch.setattr(gate.time, "sleep", lambda _: None)
    with pytest.raises(ValueError, match="ci.yml did not pass"):
        gate.wait_for_checks(REPO, SHA)


def test_bounded_wait(monkeypatch):
    pending = run("nightly.yml", status="waiting", conclusion=None)
    monkeypatch.setattr(gate, "api", Mock(side_effect=[runs(run()), runs(pending)] * 2))
    monkeypatch.setattr(gate.time, "monotonic", Mock(side_effect=[10, 2409, 2410]))
    sleep = Mock()
    monkeypatch.setattr(gate.time, "sleep", sleep)
    with pytest.raises(ValueError, match="Timed out"):
        gate.wait_for_checks(REPO, SHA)
    sleep.assert_called_once_with(1)


@pytest.mark.parametrize("error", [subprocess.CalledProcessError(1, "gh"), subprocess.TimeoutExpired("gh", 30)])
def test_api_error_retries_both_workflows(monkeypatch, error):
    pending = run("nightly.yml", status="in_progress", conclusion=None)
    api = Mock(side_effect=[
        runs(run()), runs(pending), runs(run()), error,
        runs(run()), runs(run("nightly.yml")), jobs("ci.yml"), jobs("nightly.yml"),
    ])
    monkeypatch.setattr(gate, "api", api)
    sleep = Mock()
    monkeypatch.setattr(gate.time, "sleep", sleep)
    gate.wait_for_checks(REPO, SHA)
    assert sleep.call_count == 2


def test_api_errors_share_wait_deadline(monkeypatch):
    monkeypatch.setattr(gate, "api", Mock(side_effect=subprocess.CalledProcessError(1, "gh")))
    monkeypatch.setattr(gate.time, "monotonic", Mock(side_effect=[10, 11, 2410]))
    sleep = Mock()
    monkeypatch.setattr(gate.time, "sleep", sleep)
    with pytest.raises(ValueError, match="Timed out"):
        gate.wait_for_checks(REPO, SHA)
    sleep.assert_called_once_with(60)


@pytest.mark.parametrize("state", ["queued", "failure", "timeout", "success"])
def test_publish_retry_rechecks_without_sleeping(monkeypatch, state):
    nightly = run("nightly.yml", conclusion=state)
    if state == "queued":
        nightly.update(status="queued", conclusion=None)
    result = subprocess.TimeoutExpired("gh", 30) if state == "timeout" else runs(nightly)
    api = Mock(side_effect=[runs(run()), result, jobs("ci.yml"), jobs("nightly.yml")])
    monkeypatch.setattr(gate, "api", api)
    sleep = Mock()
    monkeypatch.setattr(gate.time, "sleep", sleep)
    if state == "success":
        gate.wait_for_checks(REPO, SHA, no_wait=True)
        assert api.call_count == 4
    else:
        with pytest.raises((ValueError, subprocess.TimeoutExpired)):
            gate.wait_for_checks(REPO, SHA, no_wait=True)
    sleep.assert_not_called()
