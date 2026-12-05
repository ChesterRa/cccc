#!/usr/bin/env python3
"""Offline official-protocol fixture: no provider network, credentials or commands."""
import json
import os
import sys
import uuid
from pathlib import Path

args = sys.argv[1:]
with (Path.cwd() / "fixture_args.jsonl").open("a", encoding="utf-8") as record:
    record.write(json.dumps(args) + "\n")
# CCCC runs agy's own ACP in agy's default data directory, one worker per session.
launch_ok = args[:2] == ["acp", "--process-per-session"] and set(args[2:]) <= {
    "--dangerously-skip-permissions"
}

session_id = ""
active = None
pending_permission = None


def emit(value):
    print(json.dumps({"jsonrpc": "2.0", **value}), flush=True)


def update(text):
    emit({"method": "session/update", "params": {
        "sessionId": session_id, "update": {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": text}}}})


def finish(reason="end_turn"):
    global active, pending_permission
    if active is not None:
        emit({"id": active, "result": {"stopReason": reason}})
        active = None
    pending_permission = None


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    params = request.get("params", {})
    with open(Path.cwd() / "fixture_requests.jsonl", "a") as record:
        record.write(json.dumps(request) + "\n")
    if method is None:
        if request.get("id") == pending_permission:
            update("permission:" + json.dumps(request["result"]))
            finish()
        continue
    if method == "initialize":
        if not launch_ok:
            emit({"id": request["id"], "error": {
                "code": -32603, "message": "Unexpected fixture arguments",
            }})
            continue
        environment = Path.cwd() / "fixture_environment.json"
        if environment.is_file():
            expected = json.loads(environment.read_text(encoding="utf-8"))
            changed = [name for name, value in expected.items() if os.environ.get(name) != value]
            if changed:
                emit({"id": request["id"], "error": {
                    "code": -32603, "message": "Unexpected fixture environment: " + ", ".join(changed),
                }})
                continue
        result = {"protocolVersion": 1, "agentCapabilities": {"loadSession": True}}
    elif method in ("session/new", "session/load") and (Path.cwd() / "fixture_require_login").exists():
        # agy uses these words to report a missing login.
        emit({"id": request["id"], "error": {"code": -32000, "message": "Authentication required"}})
        continue
    elif method == "session/load" and (Path.cwd() / "fixture_reject_load").exists():
        emit({"id": request["id"], "error": {"code": -32002, "message": "Fixture session unavailable"}})
        continue
    elif method in ("session/new", "session/load"):
        session_id = params.get("sessionId") or str(uuid.uuid4())
        result = {"sessionId": session_id}
    elif method == "session/set_config_option":
        if params["configId"] == "model" and (Path.cwd() / "fixture_reject_model").exists():
            emit({"id": request["id"], "error": {"code": -32602, "message": "Unavailable model"}})
            continue
        if params["configId"] == "mode" and params["value"] == "yolo":
            emit({"id": request["id"], "error": {"code": -32602, "message": "Unknown mode: yolo"}})
            continue
        result = {}
    elif method == "session/prompt":
        if active is not None:
            emit({"id": request["id"], "error": {"code": -32000, "message": "Concurrent prompt"}})
            continue
        active = request["id"]
        text = params["prompt"][0]["text"]
        if "DISCONNECT_BEFORE_RECEIPT" in text:
            sys.exit(0)
        if "REJECT_BEFORE_RECEIPT" in text:
            emit({"id": active, "error": {"code": -32000, "message": "Synthetic admission failure"}})
            active = None
            continue
        if "DELAY_RECEIPT" in text:
            continue
        # A replay and a different session must not admit this request.
        emit({"method": "session/update", "params": {"sessionId": session_id,
            "_meta": {"isReplay": True}, "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "REPLAY"}}}})
        emit({"method": "session/update", "params": {"sessionId": "wrong-session",
            "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "FOREIGN"}}}})
        if "PERMISSION" in text:
            pending_permission = "permission-opaque-id"
            emit({"id": pending_permission, "method": "session/request_permission", "params": {
                "sessionId": session_id,
                "toolCall": {"title": "Synthetic command", "kind": "execute", "rawInput": {"command": "fixture only"}},
                "options": [{"optionId": "once", "kind": "allow_once"}, {"optionId": "never", "kind": "reject_once"}]}})
        else:
            update("live:" + text)
            if "FAIL_AFTER_RECEIPT" in text:
                emit({"id": active, "error": {"code": -32000, "message": "Synthetic provider failure"}})
                active = None
                continue
            if "HOLD" not in text:
                finish()
        continue
    elif method == "fixture/finish":
        finish()
        result = {}
    elif method == "session/cancel":
        finish("cancelled")
        continue
    else:
        result = {}
    emit({"id": request["id"], "result": result})
