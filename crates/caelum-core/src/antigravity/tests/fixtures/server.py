#!/usr/bin/env python3
import json
import os
import sys
import threading
import time

ROOT = os.path.dirname(os.path.abspath(__file__))

if "--print" in sys.argv and "/skills" in sys.argv:
    assert sys.argv[1:] == ["--print", "/skills", "--output-format", "json", "--no-server", "--print-timeout", "30s"]
    if os.path.exists(os.path.join(ROOT, "stall-report")):
        open(os.path.join(ROOT, "printing"), "w").close()
        time.sleep(30)
    name = "review-" + os.path.basename(os.getcwd())
    print(json.dumps({"command": {"name": "skills", "data": {"skills": [
        {"name": name, "description": "Review the checkout", "builtin": False},
        {"name": name, "description": "Duplicate"},
        {"name": "model-only", "description": "Not offered via ACP"},
    ]}}}))
    sys.exit(0)

if "--print" in sys.argv and "/usage" in sys.argv:
    print(json.dumps({
        "conversation_id": "",
        "status": "SUCCESS",
        "num_turns": 0,
        "command": {
            "name": "usage",
            "data": {
                "description": "Shared weekly and 5-hour limits.",
                "groups": [
                    {
                        "name": "Gemini Models",
                        "description": "Gemini 4 Neon, Gemini 4 Hydrogen",
                        "buckets": [
                            {
                                "id": "gemini-weekly",
                                "name": "Weekly Limit Remaining",
                                "description": "Refreshes in 5 days.",
                                "window": "weekly",
                                "remaining_fraction": 0.4,
                                "reset_time": "2026-11-28T17:16:29Z",
                            }
                        ],
                    }
                ],
            },
        },
    }))
    sys.exit(0)

if "--print" in sys.argv:
    root_dir = os.path.dirname(os.path.abspath(__file__))
    if os.path.exists(os.path.join(root_dir, "title-error")):
        sys.stderr.write("title model unavailable\n")
        sys.exit(1)
    idx = sys.argv.index("--print")
    prompt = sys.argv[idx + 1] if idx + 1 < len(sys.argv) else ""
    with open(os.path.join(root_dir, "title-requests.jsonl"), "a", encoding="utf-8") as f:
        f.write(json.dumps({"prompt": prompt, "cwd": os.getcwd(), "args": sys.argv[1:]}) + "\n")
    print(json.dumps({
        "conversation_id": "title-gen",
        "status": "SUCCESS",
        "response": "\"Regenerated Antigravity Title.\"\n",
    }))
    sys.exit(0)

STATE_FILE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "fake-agy-state.json")
LAUNCH_LOG = os.path.join(os.path.dirname(os.path.abspath(__file__)), "launch-info.jsonl")
with open(LAUNCH_LOG, "a", encoding="utf-8") as f:
    f.write(json.dumps({"argv": sys.argv[1:], "cwd": os.getcwd()}) + "\n")


def load_state():
    if os.path.exists(STATE_FILE):
        with open(STATE_FILE, "r", encoding="utf-8") as f:
            data = json.load(f)
            # A new ACP process can reset the configuration on load. List
            # rows have no mode, effort or model fields to recover it from.
            for session in data["sessions"].values():
                session.update(model="gemini-4-neon", effort="high", mode="default")
            return {
                "sessions": data.get("sessions", {}),
                "counter": data.get("counter", 0),
                "pending_permissions": {},
            }
    return {"sessions": {}, "counter": 0, "pending_permissions": {}}


def save_state():
    with open(STATE_FILE, "w", encoding="utf-8") as f:
        json.dump(
            {"sessions": state["sessions"], "counter": state["counter"]},
            f,
        )


state = load_state()
held = {}
write_lock = threading.Lock()


def send(obj):
    with write_lock:
        sys.stdout.write(json.dumps(obj) + "\n")
        sys.stdout.flush()


def notify(session_id, update):
    send({
        "jsonrpc": "2.0",
        "method": "session/update",
        "params": {"sessionId": session_id, "update": update},
    })


def session_payload(session_id, model="gemini-4-neon", effort="high", mode="default"):
    result = {
        "sessionId": session_id,
        "models": {
            "currentModelId": f"{model}-{effort}",
            "availableModels": [
                {"modelId": "gemini-4-neon-low", "name": "Gemini 4 Neon (Low)"},
                {"modelId": "gemini-4-neon-medium", "name": "Gemini 4 Neon (Medium)"},
                {"modelId": "gemini-4-neon-high", "name": "Gemini 4 Neon (High)"},
                {"modelId": "claude-opus-5-5-medium", "name": "Claude Opus 5.5 (Medium)"},
                {"modelId": "claude-opus-5-5-high", "name": "Claude Opus 5.5 (High)"},
            ],
        },
        "modes": {
            "currentModeId": mode,
            "availableModes": [
                {"id": "default", "name": "Default", "description": "Ask before edits"},
                {"id": "plan", "name": "Plan", "description": "Plan before executing"},
            ],
        },
        "configOptions": [
            {
                "id": "model",
                "name": "Model",
                "category": "model",
                "type": "select",
                "currentValue": model,
                "options": [
                    {"value": "gemini-4-neon", "name": "Gemini 4 Neon"},
                    {"value": "claude-opus-5-5", "name": "Claude Opus 5.5"},
                ],
            },
            {
                "id": "thought_level",
                "name": "Thinking Level",
                "category": "thought_level",
                "type": "select",
                "currentValue": effort,
                "options": [
                    {"value": "low", "name": "Low"},
                    {"value": "medium", "name": "Medium"},
                    {"value": "high", "name": "High"},
                ],
            },
            {
                "id": "mode",
                "name": "Mode",
                "category": "mode",
                "type": "select",
                "currentValue": mode,
                "options": [
                    {"value": "default", "name": "Default"},
                    {"value": "plan", "name": "Plan"},
                ],
            },
        ],
        "_meta": {
            "antigravity": {
                "tier": {
                    "name": "Google AI Pro",
                    "id": "g1-pro-tier",
                    "upgradeUri": "https://antigravity.google/g1-upgrade",
                }
            }
        },
    }
    if os.path.basename(state["sessions"][session_id]["cwd"]) == "config-only":
        del result["modes"]
        result["configOptions"][2]["id"] = "permission_mode"
    return result


def commands(sid):
    project = os.path.basename(state["sessions"][sid]["cwd"])
    if project == "delayed":
        time.sleep(0.05)
    notify(sid, {
        "sessionUpdate": "available_commands_update",
        "availableCommands": [
            {"name": "plan", "description": "Plan before executing"},
            {"name": "compact", "description": "Compact conversation"},
            {"name": "review-" + project, "description": "Review the checkout"},
        ],
    })


def run_prompt(req_id, session_id, blocks):
    text = " ".join(b.get("text", "") for b in blocks if b.get("type") == "text").strip()
    sess = state["sessions"][session_id]
    sess["history"].append({"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": text}})

    if text in ("disconnect", "hold-open"):
        held[session_id] = req_id
        update = {"sessionUpdate": "tool_call", "toolCallId": "launch", "status": "in_progress",
                  "name": "invoke_subagent", "args": {"TypeName": "self", "Role": "Check retries",
                                                       "Prompt": "Find the retry limit"}}
        sess["history"].append(update)
        save_state()
        notify(session_id, update)
        if text == "disconnect":
            os._exit(1)
        return

    if text == "/compact":
        save_state()
        send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "end_turn", "usage": {"inputTokens": 123}}})
        return

    if text == "linked-launch":
        # Exercise the optional structured-link path. Real 1.6.4 launches
        # normally finish without any child ID or separate tool output.
        child = "child-" + session_id
        state["sessions"][child] = dict(sess, title="Check retries", history=[
            {"sessionUpdate": "user_message_chunk", "content": {"type": "text", "text": "Trace retries"}},
            {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Three attempts."}},
        ])
        updates = [
            {"sessionUpdate": "tool_call", "toolCallId": "launch", "name": "invoke_subagent",
             "status": "in_progress", "args": {"Role": "Check retries", "TypeName": "research"},
             "rawInput": {"Prompt": "Trace retries"}},
            {"sessionUpdate": "tool_call_update", "toolCallId": "launch",
             "content": [{"type": "content", "content": {"type": "text", "text": "Investigating"}}]},
            {"sessionUpdate": "tool_call_update", "toolCallId": "launch",
             "rawOutput": {"childSessionId": child}},
            {"sessionUpdate": "tool_call_update", "toolCallId": "launch", "status": "completed",
             "rawOutput": {"output": "Three attempts."}},
        ]
        sess["history"].extend(updates)
        save_state()
        for update in updates:
            notify(session_id, update)
        send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "end_turn"}})
        return

    if text == "/plan":
        sess["mode"] = "plan"
        notify(session_id, {"sessionUpdate": "current_mode_update", "currentModeId": "plan"})
        notify(session_id, {"sessionUpdate": "config_option_update",
                            "configOptions": [{"id": "thought_level", "currentValue": "medium"}]})
        sess["effort"] = "medium"

    if "ask-me" in text:
        q_input = {
            "questions": [
                {
                    "question": "Which color do you prefer?",
                    "options": ["Red", "Blue"],
                    "is_multi_select": False,
                }
            ]
        }
        q_start = {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-ask",
            "name": "ask_question",
            "kind": "other",
            "title": "Run ask_question",
            "status": "in_progress",
            "rawInput": q_input,
        }
        q_pending = {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-ask",
            "name": "ask_question",
            "kind": "other",
            "title": "Run ask_question",
            "status": "pending",
            "rawInput": q_input,
        }
        q_msg = {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "\nWhich color do you prefer?\n- [1] Red\n- [2] Blue\n"},
        }
        for u in (q_start, q_pending, q_msg):
            notify(session_id, u)
            sess["history"].append(u)
        sess["pending_question"] = "call-ask"
        save_state()
        send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "end_turn"}})
        return

    if sess.pop("pending_question", None) == "call-ask":
        q_done = {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-ask",
            "name": "ask_question",
            "status": "completed",
            "rawOutput": {"output": text},
        }
        notify(session_id, q_done)
        sess["history"].append(q_done)
        reply = f"answered:{text}"
    elif "background-task" in text:
        bg_start = {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-bg",
            "name": "run_command",
            "kind": "execute",
            "title": "make check",
            "status": "in_progress",
            "rawInput": {"CommandLine": "make check", "WaitMsBeforeAsync": 500},
        }
        yield_msg = {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "Running make check. I'll update you once it finishes."},
        }
        yield_usage = {"sessionUpdate": "usage_update", "used": 1000, "size": 1048576}
        notify(session_id, bg_start)
        notify(session_id, yield_msg)
        notify(session_id, yield_usage)
        sess["history"].extend([bg_start, yield_msg, yield_usage])
        save_state()
        send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "end_turn"}})

        time.sleep(0.3)
        bg_done = {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-bg",
            "status": "completed",
            "rawOutput": {"output": "Command exited with code 0.\n\nCommand output:\nok"},
        }
        notify(session_id, bg_done)
        sess["history"].append(bg_done)

        followup_usage = {"sessionUpdate": "usage_update", "used": 1200, "size": 1048576}
        followup_start = {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-followup",
            "name": "run_command",
            "kind": "execute",
            "title": "echo verified",
            "status": "in_progress",
            "rawInput": {"CommandLine": "echo verified"},
        }
        followup_done = {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-followup",
            "status": "completed",
            "rawOutput": {"output": "Command exited with code 0.\n\nCommand output:\nverified"},
        }
        final_msg = {
            "sessionUpdate": "agent_message_chunk",
            "content": {"type": "text", "text": "\n\nAll checks passed."},
        }
        final_usage = {"sessionUpdate": "usage_update", "used": 1400, "size": 1048576}
        for u in (followup_usage, followup_start, followup_done, final_msg, final_usage):
            notify(session_id, u)
            sess["history"].append(u)
        save_state()
        return

    elif "need-permission" in text:
        perm_id = f"perm-{req_id}"
        ev = threading.Event()
        box = {}
        state["pending_permissions"][perm_id] = (ev, box)
        tool = {
            "toolCallId": "call-perm", "name": "run_command", "kind": "execute",
            "title": "Run shell command", "rawInput": {"command": "echo hi"},
        }
        options = [
            {"optionId": "allow", "name": "Allow", "kind": "allow_once"},
            {"optionId": "deny", "name": "Deny", "kind": "reject_once"},
        ]
        if text.startswith("need-permission-mcp"):
            # agy 1.6.7 session/request_permission, including the duplicate args.
            server = "other" if text.endswith("-other") else "caelum"
            args = {"Arguments": {"id": "123"}, "ServerName": server, "ToolName": "sessions_status"}
            tool = {
                "sessionUpdate": "tool_call", "toolCallId": "call_1", "status": "pending",
                "name": "call_mcp_tool", "kind": "execute", "title": "MCP Tool sessions_status",
                "args": args, "rawInput": args,
            }
        elif text.endswith("-write"):
            tool.update(name="write_file", kind="edit", title="caelum/sessions_status",
                        rawInput={"Path": "caelum/sessions_status", "Content": "hello"})
        if text.endswith("-deny-only"):
            options = options[1:]
        elif not text.endswith("-once"):
            options.append({"optionId": "remember", "name": "Always allow", "kind": "allow_always"})
        send({
            "jsonrpc": "2.0",
            "id": perm_id,
            "method": "session/request_permission",
            "params": {"sessionId": session_id, "toolCall": tool, "options": options},
        })
        ev.wait(timeout=10)
        outcome = box.get("result", {}).get("outcome", {})
        if outcome.get("outcome") == "cancelled":
            send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "cancelled"}})
            return
        reply = f"permission:{outcome.get('optionId', outcome.get('outcome', 'unknown'))}"
    else:
        thought = {"sessionUpdate": "agent_thought_chunk", "content": {"type": "text", "text": "Checking files."}}
        cwd = sess["cwd"]
        read_start = {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-read",
            "name": "read_file",
            "kind": "read",
            "title": "Read README.md",
            "status": "in_progress",
            "rawInput": {"Path": f"{cwd}/README.md", "StartLine": 1, "EndLine": 5},
        }
        read_done = {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-read",
            "status": "completed",
            "rawOutput": {
                "output": "Created At: 2026-11-22T01:00:00Z\nCompleted At: 2026-11-22T01:00:01Z\nShowing lines 1-2 of 2\n1: # Caelum\n2: Hello"
            },
        }
        edit_start = {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-edit",
            "name": "edit_file",
            "kind": "edit",
            "title": "File src/lib.rs",
            "status": "in_progress",
            "rawInput": {
                "Path": f"{cwd}/src/lib.rs",
                "Target": "fn old() {}\n",
                "Replacement": "fn new() {\n    println!(\"ok\");\n}\n",
            },
        }
        edit_done = {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-edit",
            "status": "completed",
            "content": [{
                "type": "diff",
                "path": f"{cwd}/src/lib.rs",
                "oldText": "fn old() {}\n",
                "newText": "fn new() {\n    println!(\"ok\");\n}\n",
            }],
        }
        write_done = {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-write",
            "name": "write_file",
            "kind": "edit",
            "title": "File notes.md",
            "status": "completed",
            "rawInput": {"Path": "notes.md", "Content": "line 1\nline 2\n", "Overwrite": True},
        }
        run_done = {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-run",
            "name": "run_command",
            "kind": "execute",
            "title": "cargo test",
            "status": "completed",
            "rawInput": {"CommandLine": "cargo test", "toolSummary": "Run tests"},
            "rawOutput": {
                "output": "Created At: 2026-11-22T01:00:00Z\nCompleted At: 2026-11-22T01:00:01Z\nCommand exited with code 0.\n\nCommand output:\ntest result: ok."
            },
        }
        subagent_start = {
            "sessionUpdate": "tool_call",
            "toolCallId": "call-subagent",
            "name": "invoke_subagent",
            "kind": "other",
            "title": "Run invoke_subagent",
            "status": "in_progress",
            "args": {
                "TypeName": "research",
                "Role": "Codebase Researcher",
            },
            "rawInput": {
                "Prompt": "Inspect lib.rs",
                "Model": "inherit",
            },
        }
        subagent_done = {
            "sessionUpdate": "tool_call_update",
            "toolCallId": "call-subagent",
            "status": "completed",
            "rawOutput": {"output": "Found 1 symbol"},
        }
        updates = [thought, read_start, read_done, edit_start, edit_done, write_done, run_done, subagent_start, subagent_done]
        for u in updates:
            notify(session_id, u)
        sess["history"].extend(updates)
        reply = f"echo:{sess['model']}:{sess['effort']}:{sess['mode']}:{text}"

    msg = {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": reply}}
    usage = {"sessionUpdate": "usage_update", "used": 1234, "size": 1048576}
    notify(session_id, msg)
    notify(session_id, usage)
    sess["history"].extend([msg, usage])
    save_state()
    send({"jsonrpc": "2.0", "id": req_id, "result": {"stopReason": "end_turn"}})


for raw in sys.stdin:
    raw = raw.strip()
    if not raw:
        continue
    msg = json.loads(raw)
    if "method" not in msg and "id" in msg:
        perm_id = str(msg["id"])
        if perm_id in state["pending_permissions"]:
            ev, box = state["pending_permissions"].pop(perm_id)
            box["result"] = msg.get("result", {})
            ev.set()
        continue

    method = msg.get("method")
    req_id = msg.get("id")
    params = msg.get("params") or {}

    if method in ("session/new", "session/load"):
        with open(os.path.join(ROOT, "mcp.jsonl"), "a") as log:
            log.write(json.dumps([method, params["mcpServers"]]) + "\n")

    if method == "initialize":
        if os.path.exists(os.path.join(ROOT, "stall-init")):
            open(os.path.join(ROOT, "initializing"), "w").close()
            continue
        if os.path.exists(os.path.join(ROOT, "fail-init")):
            send({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32001, "message": "Initialization failed"}})
            continue
        send({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": {
                "protocolVersion": 1,
                "agentCapabilities": {"loadSession": True, "sessionCapabilities": {"list": {}, "load": {}, "close": {}}},
                "agentInfo": {"name": "Fake Antigravity ACP", "version": "1.0.0"},
            },
        })
    elif method == "session/new":
        state["counter"] += 1
        sid = f"acp-sess-{state['counter']}"
        state["sessions"][sid] = {
            "cwd": params.get("cwd", ""),
            "title": "New session",
            "updatedAt": "2026-11-22T01:00:00Z",
            "model": "gemini-4-neon",
            "effort": "high",
            "mode": "default",
            "history": [],
        }
        save_state()
        send({"jsonrpc": "2.0", "id": req_id, "result": session_payload(sid)})
        commands(sid)
    elif method == "session/list":
        cwd = params.get("cwd", "")
        sessions = [
            {
                "sessionId": sid,
                "cwd": info["cwd"],
                "title": info["title"],
                "updatedAt": info["updatedAt"],
            }
            for sid, info in state["sessions"].items()
            if not cwd or info["cwd"] == cwd
        ]
        send({"jsonrpc": "2.0", "id": req_id, "result": {"sessions": sessions}})
    elif method == "session/load":
        sid = params["sessionId"]
        info = state["sessions"].get(sid)
        if info is None or os.path.exists(os.path.join(ROOT, "fail-load")):
            send({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32002, "message": f"Session not found: {sid}"}})
            continue
        if info.pop("pending_question", None) == "call-ask":
            info["history"].append({
                "sessionUpdate": "tool_call_update",
                "toolCallId": "call-ask",
                "name": "ask_question",
                "status": "failed",
                "rawOutput": {"error": "Tool execution was canceled"},
            })
            save_state()
        for update in info["history"]:
            notify(sid, update)
        if sid.startswith("child-"):
            commands(sid)
        send({
            "jsonrpc": "2.0",
            "id": req_id,
            "result": session_payload(sid, info["model"], info["effort"], info["mode"]),
        })
        if sid.startswith("child-"):
            notify(sid, {"sessionUpdate": "usage_update", "used": 42, "size": 1048576})
        else:
            commands(sid)
    elif method == "session/close":
        state["sessions"].pop(params.get("sessionId"), None)
        save_state()
        send({"jsonrpc": "2.0", "id": req_id, "result": {}})
    elif method == "session/set_config_option":
        sid = params["sessionId"]
        info = state["sessions"][sid]
        if params.get("configId") == "model":
            info["model"] = params["value"]
            info["effort"] = "medium"
        elif params.get("configId") == "thought_level":
            info["effort"] = params["value"]
        elif params.get("configId") == "permission_mode":
            info["mode"] = params["value"]
        else:
            raise AssertionError(params)
        save_state()
        config = session_payload(sid, info["model"], info["effort"], info["mode"])["configOptions"]
        send({"jsonrpc": "2.0", "id": req_id, "result": {"configOptions": config}})
    elif method == "session/set_mode":
        sid = params["sessionId"]
        if params["modeId"] not in ("default", "plan") or state["sessions"][sid]["cwd"].endswith("config-only"):
            send({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32602, "message": "Invalid mode"}})
            continue
        state["sessions"][sid]["mode"] = params["modeId"]
        save_state()
        send({"jsonrpc": "2.0", "id": req_id, "result": {}})
    elif method == "session/prompt":
        sid = params["sessionId"]
        blocks = params.get("prompt", [])
        threading.Thread(target=run_prompt, args=(req_id, sid, blocks), daemon=True).start()
    elif method == "session/cancel":
        pending = held.pop(params["sessionId"], None)
        if pending is not None:
            send({"jsonrpc": "2.0", "id": pending, "result": {"stopReason": "cancelled"}})
    elif req_id is not None:
        send({"jsonrpc": "2.0", "id": req_id, "error": {"code": -32601, "message": f"Unknown method {method}"}})

with open(os.path.join(ROOT, "eof"), "a", encoding="utf-8") as f:
    f.write("closed\n")
if os.path.exists(os.path.join(ROOT, "stall-exit")):
    time.sleep(30)
