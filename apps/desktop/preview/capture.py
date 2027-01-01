#!/usr/bin/env python3
"""Capture the real native views with deterministic design data."""
from pathlib import Path
import argparse
from concurrent.futures import ThreadPoolExecutor
import json
import os
import subprocess
import sys
import time
from typing import NamedTuple

root = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(root / "scripts/dev"))
from ci_scope import SMOKE, scope

WORK_GROUP = "live-work-fold-opencode-work-reasoning-0"
scenes = ("", "inspector", "compact", "settings", "providers", "provider-error", "notifications", "storage", "about", "models", "models-empty", "launcher", "session", "timeline", "timeline-empty", "usage", "usage-loading", "stats", "stats-empty", "stats-loading", "stats-error", "commands", "shells", "working", "thinking", "retrying", "stopping", "empty", "error", "review-loading", "review-error", "review-threads", "discussion", "tools", "review", "checks", "mentions", "images", "image-preview", "files", "files-tree", "files-loading", "changes-empty", "changes-statuses", "approval", "questions", "crowded", "worktrees", "worktrees-loading", "worktrees-error")
interactions = {
    "workspace-recovery": ("workspace-recovery", []),
    "window-chrome": ("inspector", []),
    "window-chrome-collapsed": ("inspector", [{"t": 0.25, "key": "sidebar-toggle"}]),
    "thread-chats": ("thread-tabs", [{"t": 0.35, "key": "nav-chats"}]),
    "thread-chats-home": ("thread-tabs", [{"t": 0.25, "key": "nav-chats"}, {"t": 0.5, "key": "nav-home"}]),
    "thread-switcher": ("thread-tabs", [{"t": 0.35, "key": "thread-switcher-trigger"}]),
    "recent-threads": ("thread-tabs", [
        {"t": 0.20, "hold": "ctrl"},
        {"t": 0.30, "type": "key", "name": "Tab", "ctrl": True},
    ]),
    "session-focus-model": ("provider-agents", [{"t": 0.25, "key": "settings-focus-model-trigger"}]),
    "antigravity-modes": ("antigravity-composer", [{"t": 0.25, "key": "agent-trigger"}]),
    "antigravity-subagent": ("antigravity-composer", [
        {"t": 0.1, "type": "key", "name": "Escape"},
        {"t": 0.35, "key": "subagent-0-acp-tool-review"},
        {"t": 0.65, "type": "scroll", "key": "live-transcript-0", "dy": -180, "dur": 0.15},
    ]),
    "ssh-providers": ("ssh-worktree", [{"t": 0.25, "key": "nav-settings"}, {"t": 0.5, "key": "settings-providers"}]),
    "ssh-provider-scope": ("ssh-worktree", [
        {"t": 0.2, "key": "nav-settings"}, {"t": 0.4, "key": "settings-providers"},
        {"t": 0.6, "key": "provider-scope-trigger"}, {"t": 0.8, "type": "move", "x": 0, "y": 0},
    ]),
    "ssh-diagnostics": ("ssh-worktree", [
        {"t": 0.25, "key": "nav-settings"},
        {"t": 0.5, "key": "settings-providers"},
        {"t": 0.75, "key": "provider-diagnose"},
    ]),
    "vm-providers": ("native-connected", [{"t": 0.25, "key": "nav-settings"}, {"t": 0.5, "key": "settings-providers"}]),
    "sidebar-provider-error": ("provider-error", [{"t": 0.25, "type": "key", "name": "Escape"}]),
    "thread-groups": ("thread-groups", []),
    "thread-groups-open": ("thread-groups", [{"t": 0.35, "key": "t-project-/projects/caelum"}]),
    "thread-pins": ("thread-groups", [
        {"t": 0.2, "type": "secondary-click", "key": "t-project-/projects/caelum"},
        {"t": 0.4, "key": "pin-project"},
        {"t": 0.7, "key": "t-project-/projects/caelum"},
    ]),
    "thread-preview": ("thread-tabs", [{"t": 0.5, "type": "move", "key": "t-local-4"}]),
    "split-switcher": ("composer-split-many", [{"t": 0.35, "key": "split-switcher-trigger"}]),
    "split-overview": ("composer-split", [
        {"t": 0.25, "key": "split-toggle-orientation"},
        {"t": 0.55, "type": "key", "name": "j", "cmd": True},
        {"t": 0.85, "paste": "review"},
    ]),
    "command-palette": ("session-feed", [{"t": 0.25, "type": "key", "name": "k", "cmd": True}]),
    "command-search": ("ssh-worktree", [
        {"t": 0.25, "type": "key", "name": "k", "cmd": True},
        {"t": 0.5, "paste": "build-box main"},
    ]),
    "command-pr": ("session-feed", [
        {"t": 0.25, "type": "key", "name": "k", "cmd": True},
        {"t": 0.5, "paste": "#42"},
    ]),
    "command-split": ("sidebar-worktrees-projects", [
        {"t": 0.25, "type": "key", "name": "k", "cmd": True},
        {"t": 0.5, "paste": "split horizontal"},
        {"t": 0.7, "type": "key", "name": "Enter"},
    ]),
    "command-empty": ("session-feed", [
        {"t": 0.25, "type": "key", "name": "k", "cmd": True},
        {"t": 0.5, "paste": "unlisted project"},
    ]),
    "split-side-question": ("composer-split", [
        {"t": 0.25, "type": "key", "name": "k", "cmd": True},
        {"t": 0.5, "paste": "Side question"},
        {"t": 0.7, "type": "key", "name": "Enter"},
        {"t": 1.0, "paste": "Which shortcut takes me back to the first pane?"},
    ]),
    "file-switcher": ("files-tabs", [{"t": 0.35, "key": "file-switcher-trigger"}]),
    "project-switcher": ("project-destinations", [
        {"t": 0.25, "key": "open-launcher"},
        {"t": 0.8, "type": "move", "key": "picker-selection"},
    ]),
    "project-switcher-menu": ("project-destinations", [
        {"t": 0.25, "key": "open-launcher"}, {"t": 0.5, "key": "picker-manage"},
        {"t": 0.75, "type": "move", "key": "launch-remote-settings"},
    ]),
    "project-switcher-search": ("project-destinations", [
        {"t": 0.25, "key": "open-launcher"}, {"t": 0.5, "paste": "rune fix/ navigation"},
    ]),
    "ssh-launcher-search": ("project-destinations", [
        {"t": 0.2, "type": "key", "name": "n", "cmd": True, "shift": True},
        {"t": 0.45, "paste": "build-box /srv"},
    ]),
    "ssh-launcher-match": ("project-destinations", [
        {"t": 0.2, "type": "key", "name": "n", "cmd": True, "shift": True},
        {"t": 0.45, "paste": "build-box /srv"},
        {"t": 0.75, "type": "key", "name": "Enter"},
        {"t": 0.95, "type": "move", "x": 0, "y": 0},
    ]),
    "launcher-search": ("project-destinations", [
        {"t": 0.2, "type": "key", "name": "n", "cmd": True, "shift": True},
        {"t": 0.45, "paste": "rune fix/ navigation"},
    ]),
    "checkpoint-restore": ("checkpoints", [{"t": 0.25, "key": "checkpoint-restore"}]),
    "handoff-review": ("handoff", [{"t": 0.25, "key": "handoff-generate"}]),
    "context-usage-details": ("messages", [{"t": 0.25, "key": "context-usage"}]),
    "context-warning": ("context-warning", []),
    "session-cost": ("session-cost", [{"t": 0.25, "key": "context-usage"}]),
    "context-limit": ("session-cost", []),
    "vm-tool-output": ("remote-trace", []),
    "vm-work": ("remote-work", []),
    "vm-work-expanded": ("remote-work", [{"t": 0.25, "key": "vm-work-checkout-example-summary"}, {"t": 0.5, "type": "move", "x": 0, "y": 0}]),
    "vm-reasoning-summary": ("remote-trace", [{"t": 0.2, "key": "vm-tool-checkout-example-test-call"}, {"t": 0.45, "key": "vm-summary-checkout-example-summary"}]),
    "vm-first-effort": ("remote-model-draft", [{"t": 0.1, "key": "vm-model-trigger"}, {"t": 0.24, "key": "model-tab-codex"}, {"t": 0.42, "type": "move", "key": "vm-model-item-example/reasoner"}, {"t": 0.76, "key": "effort-stop-high"}]),
    "vm-first-model": ("remote-model-draft", [{"t": 0.2, "key": "vm-model-trigger"}, {"t": 0.4, "key": "vm-model-item-example/fast"}, {"t": 0.65, "key": "vm-model-trigger"}]),
    "vm-session-launcher": ("remote-machine", [{"t": 0.1, "type": "key", "name": "Escape"}, {"t": 0.3, "type": "key", "name": "n", "cmd": True, "shift": True}, {"t": 0.5, "key": "launch-provider-codex"}]),
    "vm-session-sidebar": ("remote-machine", [
        {"t": 0.1, "type": "key", "name": "Escape"},
        {"t": 0.25, "key": "vm-threads"},
        {"t": 0.45, "key": "new-vm-session"},
        {"t": 0.6, "type": "move", "x": 0, "y": 0},
    ]),
    "remote-provider": ("remote-machine", [{"t": 0.1, "type": "key", "name": "Escape"}, {"t": 0.35, "key": "vm-model-trigger"}]),
    "remote-sessions": ("remote-machine", [{"t": 0.1, "type": "key", "name": "Escape"}, {"t": 0.25, "key": "vm-threads"}, {"t": 0.45, "key": "new-vm-session"}, {"t": 0.7, "key": "vm-threads"}]),
    "remote-create-ready": ("remote-create", []),
    "remote-project-choice": ("remote-create", [{"t": 0.25, "key": "change-vm-project"}]),
    "remote-empty-workspace": ("remote-create", [
        {"t": 0.25, "key": "change-vm-project"},
        {"t": 0.5, "key": "vm-empty-workspace"},
    ]),
    "remote-remove": ("remote-working", [
        {"t": 0.15, "type": "key", "name": "n", "cmd": True, "shift": True},
        {"t": 0.35, "type": "secondary-click", "key": "launch-vm-checkout-example"},
        {"t": 0.5, "type": "key", "name": "End"},
        {"t": 0.65, "type": "key", "name": "Enter"},
    ]),
    "home-all-projects": ("session-feed-colours", [
        {"t": 0.25, "key": "nav-home"}, {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "home-continue-on-vm": ("home-draft", [{"t": 0.25, "key": "composer-target"}, {"t": 0.5, "key": "continue-on-vm"}]),
    "home-project-hover": ("home", [{"t": 0.65, "type": "move", "key": "home-destination-trigger"}]),
    "remote-handoff-new": ("remote-handoff", [{"t": 0.25, "key": "handoff-new-vm"}]),
    "question-invalid": ("questions", [{"t": 0.25, "key": "question-fixture-target-0"}, {"t": 0.5, "key": "question-submit-fixture"}]),
    "question-pending": ("questions", [{"t": 0.25, "key": "question-submit-fixture"}]),
    "conversation-overview-idle": ("session-feed", [
        {"t": 0.25, "type": "key", "name": "j", "cmd": True},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "overview-approval": ("conversation-overview", [
        {"t": 0.25, "type": "key", "name": "Down"},
    ]),
    "overview-unread": ("conversation-overview", [
        {"t": 0.25, "type": "key", "name": "Down"},
        {"t": 0.4, "type": "key", "name": "Down"},
    ]),
    **{
        f"{prefix}navigation-{mode}": (f"{prefix}pr-inbox", [
            *([{"t": 0.25, "key": f"nav-{mode}"}] if mode != "footer" else []),
            {"t": 0.5, "type": "move", "x": 0, "y": 0},
        ]) for prefix in ("", "vercel-") for mode in ("footer", "home", "settings")
    },
    **{
        f"{prefix}overview-pr-{mode}": (
            prefix + {"blocked": "pr-inbox-blocked", "checks": "pr-inbox-blocked", "worktree": "pr-worktree"}.get(mode, "pr-inbox"),
            [
                {"t": 0.2, "key": "nav-pull-requests"},
                *([{"t": 0.9, "key": f"pr-tab-{mode}"}] if mode in ("files", "checks") else []),
                {"t": 1.1, "type": "move", "x": 0, "y": 0},
            ],
        ) for prefix in ("", "vercel-") for mode in ("list", "preview", "worktree", "blocked", "files", "checks")
    },
    "overview-search": ("ssh-worktree", [
        {"t": 0.25, "type": "key", "name": "j", "cmd": True},
        {"t": 0.5, "paste": "build-box /srv"},
    ]),
    "overview-archive": ("ssh-archive", [
        {"t": 0.2, "key": "dismiss-archive"},
        {"t": 0.4, "type": "key", "name": "j", "cmd": True},
        {"t": 0.65, "key": "overview-archived"},
        {"t": 0.85, "type": "move", "x": 0, "y": 0},
    ]),
    "overview-worktree-search": ("sidebar-worktrees-projects", [
        {"t": 0.25, "type": "key", "name": "j", "cmd": True}, {"t": 0.45, "key": "overview-tab-worktrees"},
        {"t": 0.65, "key": "overview-search"}, {"t": 0.85, "paste": "rune fix/ navigation"},
    ]),
    "overview-pr-search": ("session-feed", [
        {"t": 0.25, "key": "nav-pull-requests"},
        {"t": 0.65, "key": "overview-search"}, {"t": 0.85, "paste": "rune #42"},
    ]),
    "overview-review": ("pr-inbox", [
        {"t": 0.25, "key": "nav-pull-requests"},
        {"t": 0.65, "type": "key", "name": "Enter", "shift": True},
        {"t": 0.9, "key": "review-tab-1"},
    ]),
    "overview-sidebar": ("conversation-overview", [
        {"t": 0.75, "type": "move", "x": 0, "y": 0},
    ]),
    "overview-sidebar-folded": ("conversation-overview", [
        {"t": 0.45, "key": "thread-group-project-/projects/rune"},
        {"t": 0.75, "key": "thread-group-project-/projects/website"},
        {"t": 0.9, "type": "move", "x": 0, "y": 0},
    ]),
    "session-feed-hover": ("session-feed", [{"t": 0.7, "type": "move", "key": "live-session-4"}]),
    "session-feed-preview": ("session-feed-details", [{"t": 0.2, "type": "move", "key": "session-title-3"}]),
    "session-projects": ("session-feed-details", [{"t": 0.2, "key": "live-session-3"}, {"t": 0.45, "key": "composer-projects"}]),
    "session-save-group": ("session-feed-details", [{"t": 0.2, "key": "live-session-3"}, {"t": 0.45, "key": "composer-projects"}, {"t": 0.7, "key": "name-project-group"}]),
    "session-add-projects": ("composer-options", [{"t": 0.25, "key": "composer-add"}, {"t": 0.5, "key": "composer-add-projects"}]),
    "session-feed-child-hover": ("session-feed-child", [{"t": 0.2, "type": "move", "key": "session-child-6"}]),
    "session-feed-search": ("session-feed", [
        {"t": 0.2, "key": "search-sessions"},
        {"t": 0.35, "paste": "focus"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "session-feed-group-collapsed": ("session-feed", [
        {"t": 0.2, "key": "thread-group-project-/projects/website"},
        {"t": 0.45, "key": "live-session-3"},
        {"t": 0.6, "type": "key", "name": "Left"},
        {"t": 0.8, "type": "move", "key": "thread-group-project-/projects/rune"},
        {"t": 0.95, "type": "move", "key": "close-thread-group-project-/projects/rune"},
    ]),
    "sidebar-chats": ("session-feed-chats", [
        {"t": 0.2, "key": "nav-chats"},
        {"t": 0.4, "type": "move", "x": 0, "y": 0},
    ]),
    "session-feed-drag": ("session-feed-colours", [
        {"t": 0.2, "type": "down", "key": "thread-group-project-/projects/glance"},
        {"t": 0.35, "type": "move", "key": "thread-group-project-/projects/rune"},
    ]),
    "session-feed-reorder": ("session-feed-colours", [
        {"t": 0.2, "type": "down", "key": "thread-group-project-/projects/rune"},
        {"t": 0.35, "type": "move", "key": "thread-group-project-/projects/glance"},
        {"t": 0.45, "type": "up", "key": "thread-group-project-/projects/glance"},
        {"t": 0.8, "type": "secondary-click", "key": "thread-group-project-/projects/rune"},
    ]),
    "session-feed-pr": ("session-review-feedback", [
        {"t": 0.25, "key": "session-pull-request-0"},
        {"t": 0.4, "type": "move", "x": 0, "y": 0},
    ]),
    "provider-history": ("session-feed", [{"t": 0.15, "key": "live-session-3"}, {"t": 0.3, "key": "live-draft-3"}, {"t": 0.4, "paste": "/sessions"}, {"t": 0.55, "type": "key", "name": "Enter"}]),
    "external-picker": ("external-session", [{"t": 0.15, "key": "live-draft-0"}, {"t": 0.25, "type": "key", "name": "a", "cmd": True}, {"t": 0.4, "paste": "/sessions"}, {"t": 0.55, "type": "key", "name": "Enter"}]),
    "composer-focus": ("", [{"t": 0.25, "key": "live-draft-0"}]),
    "check-details": ("overview-blocked", [
        {"t": 0.25, "key": "review-checks-toggle"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "worktree-base": ("worktree-create", [{"t": 0.25, "key": "worktree-base-trigger"}]),
    "user-copy": ("messages", [
        {"t": 0.15, "type": "scroll", "key": "live-transcript-0", "dy": 180, "dur": 0.15},
        {"t": 0.6, "type": "move", "key": "copy-user-0-opencode-formatted"},
    ]),
    **{
        f"{prefix}selection": (f"{prefix}message-actions", [
            {"t": 0.3, "type": "drag", "key": "response-md-0-opencode-action", "dx": -330},
            {"t": 0.8, "type": "move", "x": 0, "y": 0},
        ]) for prefix in ("", "vercel-")
    },
    **{
        f"{prefix}settings-automations": (f"{prefix}automations", [
            {"t": 0.2, "key": "settings-appearance"}, {"t": 0.4, "key": "settings-automations"},
            {"t": 0.65, "type": "move", "x": 0, "y": 0},
        ]) for prefix in ("", "vercel-")
    },
    "automations-create": ("automations", [{"t": 0.25, "key": "automation-new"}]),
    "automations-empty-inbox": ("automations-empty", [
        {"t": 0.25, "key": "automation-inbox"}, {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "automations-cleanup": ("automations-storage", [{"t": 0.25, "key": "automation-cleanup-review"}]),
    "automations-starter": ("automations-empty", [{"t": 0.25, "key": "automation-starter-1"}]),
    "automations-cause": ("automations-attention", [{"t": 0.25, "key": "automation-details-run-prep-failed"}]),
    "automations-history": ("automations", [{"t": 0.25, "key": "automation-history-nightly-audit"}]),
    "automations-missing": ("automations-attention", [{"t": 0.25, "key": "automation-run-result-run-vm-failed"}]),
    "automations-repeat": ("automations-editor", [{"t": 0.25, "key": "automation-repeat-trigger"}]),
    "automations-edit": ("automations", [{"t": 0.25, "key": "automation-edit-nightly-audit"}]),
    "automations-trigger": ("automations-editor", [{"t": 0.25, "key": "automation-trigger-trigger"}]),
    "automations-target": ("automations-editor", [{"t": 0.25, "key": "automation-target-trigger"}]),
    "merge-method": ("checks", [{"t": 0.25, "key": "merge-method-trigger"}]),
    "auto-merge-enabling": ("merge-blocked", [{"t": 0.25, "key": "set-auto-merge"}]),
    "auto-merge-disabling": ("merge-auto-enabled", [{"t": 0.25, "key": "set-auto-merge"}]),
    "overview-long-checks": ("overview-long", [
        {"t": 0.25, "key": "review-checks-toggle"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "workspace-menu": ("", [{"t": 0.25, "key": "workspace-trigger"}]),
    "terminal-single": ("terminal", [
        {"t": 0.2, "key": "terminal-tab-1"},
        {"t": 0.5, "key": "terminal-close"},
        {"t": 0.7, "type": "move", "x": 0, "y": 0},
    ]),
    "overview-inspector": ("overview", [{"t": 0.25, "key": "workspace-trigger"}, {"t": 0.5, "key": "workspace-item0"}]),
    "provider-dropdown": ("providers", [{"t": 0.25, "key": "Default effort-trigger"}]),
    "provider-agent-effort": ("provider-agents", [{"t": 0.25, "key": "settings-subagent-effort-explore-trigger"}]),
    "provider-orchestrator-off": ("provider-agents", [{"t": 0.25, "key": "settings-orchestrator-switch"}, {"t": 0.5, "type": "move", "x": 0, "y": 0}]),
    "composer": ("models", [
        {"t": 0.25, "key": "model-item-opencode/gemini-3-pro"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "model-hover": ("models", [
        {"t": 0.25, "key": "model-filter-connection-opencode-go"},
        {"t": 0.5, "type": "move", "key": "model-favorite-opencode-go/minimax-m2"},
    ]),
    "model-focus": ("models", [{"t": 0.25, "type": "key", "name": "Tab"}]),
    "models-connection": ("models", [{"t": 0.25, "key": "model-filter-connection-opencode-go"}]),
    **{
        f"{prefix}{label}": (f"{prefix}models", events)
        for prefix in ("", "vercel-")
        for label, events in (
            ("models-favorites", [
                {"t": 0.25, "key": "model-filter-favorites"},
                {"t": 0.45, "type": "move", "x": 0, "y": 0},
            ]),
            ("composer-multi-agent", [{"t": 0.25, "type": "key", "name": "Escape"}]),
            ("composer-single-agent", [
                {"t": 0.25, "key": "model-tab-codex"},
                {"t": 0.5, "key": "model-item-gpt-5.3-codex"},
                {"t": 0.7, "type": "move", "x": 0, "y": 0},
            ]),
        )
    },
    "models-saved": ("models", [
        {"t": 0.25, "key": "save-provider-defaults"},
        {"t": 0.45, "type": "move", "x": 0, "y": 0},
    ]),
    "models-search": ("models", [
        {"t": 0.25, "key": "model-search"},
        {"t": 0.4, "paste": "moonshot go"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "settings-hover": ("settings", [{"t": 0.25, "type": "move", "key": "settings-providers"}]),
    "settings-search": ("vercel-settings", [{"t": 0.15, "type": "key", "name": "f", "cmd": True}, {"t": 0.35, "paste": "contrast"}]),
    "settings-search-density": ("vercel-settings", [{"t": 0.15, "type": "key", "name": "f", "cmd": True}, {"t": 0.3, "paste": "relaxed"}, {"t": 0.5, "type": "key", "name": "Enter"}]),
    "settings-search-grouping": ("vercel-settings", [{"t": 0.15, "type": "key", "name": "f", "cmd": True}, {"t": 0.3, "paste": "group tool calls"}, {"t": 0.5, "type": "key", "name": "Enter"}]),
    "settings-search-fonts": ("vercel-settings", [{"t": 0.15, "type": "key", "name": "f", "cmd": True}, {"t": 0.3, "paste": "ui font"}, {"t": 0.5, "type": "key", "name": "Enter"}]),
    "settings-search-family": ("vercel-settings", [{"t": 0.15, "type": "key", "name": "f", "cmd": True}, {"t": 0.3, "paste": "dark theme family"}, {"t": 0.5, "type": "key", "name": "Enter"}]),
    "settings-search-import": ("vercel-settings", [{"t": 0.15, "type": "key", "name": "f", "cmd": True}, {"t": 0.3, "paste": "import theme"}, {"t": 0.5, "type": "key", "name": "Enter"}]),
    "worktrees-form": ("worktree-create", []),
    "worktree-prune-preview": ("worktrees", [{"t": 0.25, "key": "prune-worktrees"}]),
    "composer-permissions": ("", [{"t": 0.25, "key": "composer-add"}, {"t": 0.5, "key": "permissions-trigger"}]),
    "composer-fast-mode": ("composer-codex", [
        {"t": 0.2, "key": "model-trigger"}, {"t": 0.45, "key": "model-fast-mode"},
        {"t": 0.7, "type": "move", "x": 0, "y": 0},
    ]),
    "composer-fast": ("composer-codex", [
        {"t": 0.2, "key": "model-trigger"}, {"t": 0.45, "key": "model-fast-mode"},
        {"t": 0.7, "type": "key", "name": "Escape"},
    ]),
    "composer-add": ("composer-options", [{"t": 0.25, "key": "composer-add"}]),
    "new-session-draft": ("session-feed", [{"t": 0.25, "key": "thread-tabs-new"}]),
    "composer-target": ("composer-options", [{"t": 0.25, "key": "composer-target"}]),
    "ssh-project-target": ("ssh-project", [{"t": 0.25, "key": "composer-target"}]),
    "ssh-clone": ("ssh-checkout-picker", [
        {"t": 0.2, "key": "ssh-checkout-path"},
        {"t": 0.4, "paste": "git@github.com:caelurium/caelum.git"},
        {"t": 0.6, "type": "move", "x": 0, "y": 0},
    ]),
    "ssh-settings-search": ("ssh-machines", [
        {"t": 0.2, "key": "settings-search"},
        {"t": 0.35, "paste": "/srv/caelum"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "ssh-session-hover": ("ssh-worktree", [{"t": 0.2, "type": "move", "key": "session-machine"}]),
    "ssh-active-target": ("ssh-worktree", [{"t": 0.25, "key": "composer-target"}]),
    "ssh-folder-search": ("ssh-folders", [
        {"t": 0.2, "key": "ssh-browse-search"},
        {"t": 0.4, "paste": "caelum"},
        {"t": 0.55, "type": "key", "name": "Down"},
        {"t": 0.7, "type": "move", "x": 0, "y": 0},
    ]),
    "ssh-target-search": ("ssh-branches", [
        {"t": 0.2, "key": "composer-target"},
        {"t": 0.45, "paste": "sidebar"},
        {"t": 0.6, "type": "key", "name": "Down"},
        {"t": 0.7, "type": "move", "x": 0, "y": 0},
    ]),
    "ssh-stats-details": ("ssh-worktree", [{"t": 0.25, "key": "composer-target"}, {"t": 0.5, "key": "target-machine-stats"}]),
    "ssh-stats-settings": ("ssh-machine-detail", [{"t": 0.25, "key": "ssh-show-stats"}]),
    "ssh-new-worktree": ("ssh-worktree", [{"t": 0.25, "key": "composer-target"}, {"t": 0.5, "key": "checkout-new"}]),
    "composer-agent": ("composer-options", [{"t": 0.25, "key": "agent-trigger"}]),
    "composer-effort": ("thread-tabs", [{"t": 0.25, "key": "model-trigger"}]),
    "composer-queue-expanded": ("composer-queued", [
        {"t": 0.25, "key": "toggle-queued-messages"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "composer-queue-hover": ("composer-queued", [
        {"t": 0.25, "key": "toggle-queued-messages"},
        {"t": 0.7, "type": "move", "key": "move-queued-0-1"},
    ]),
    "composer-queue-retry": ("composer-queue-waiting", [
        {"t": 0.25, "key": "toggle-queued-messages"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "composer-inbox-expanded": ("composer-inbox", [
        {"t": 0.25, "key": "toggle-queued-messages"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "composer-inbox-scrolled": ("composer-inbox", [
        {"t": 0.25, "key": "toggle-queued-messages"},
        {"t": 0.7, "type": "scroll", "key": "composer-context-0", "dy": -240, "dur": 0.15},
    ]),
    "turn-timing-expanded": ("turn-timing", [
        {"t": 0.25, "key": "output-details-0-reply"},
        {"t": 0.45, "type": "move", "x": 0, "y": 0},
    ]),
    "overlapping-edits-open": ("overlapping-edits-many", [{"t": 0.25, "key": "edit-overlaps"}]),
    "turn-summary-files": ("turn-summary", [{"t": 0.25, "key": "turn-summary-toggle-0-reply"}]),
    "turn-summary-hover": ("turn-summary", [{"t": 0.25, "type": "move", "key": "turn-summary-review-0-reply"}]),
    "turn-summary-diff": ("turn-summary", [
        {"t": 0.25, "key": "turn-summary-toggle-0-reply"},
        {"t": 0.5, "key": "turn-summary-file-0-reply-0"},
    ]),
    "turn-summary-review": ("turn-summary", [
        {"t": 0.25, "key": "turn-summary-review-0-reply"},
    ]),
    "turn-summary-undo": ("turn-summary", [
        {"t": 0.25, "key": "turn-summary-undo-0-reply"},
    ]),
    "message-actions-hover": ("message-actions", [{"t": 0.25, "type": "move", "key": "bookmark-response-0-opencode-action"}]),
    "message-actions-pinned": ("message-actions", [{"t": 0.25, "key": "bookmark-response-0-opencode-action"}]),
    "subagents-expanded": ("subagents-mixed", [{"t": 0.25, "key": "subagents-composer-toggle"}, {"t": 0.5, "type": "move", "x": 0, "y": 0}]),
    "subagents-scrolled": ("subagents-mixed", [
        {"t": 0.25, "key": "subagents-composer-toggle"},
        {"t": 0.7, "type": "scroll", "key": "subagents-composer-list-0", "dy": -240, "dur": 0.15},
    ]),
    "thread-subagents-expanded": ("thread-subagents", [
        {"t": 0.25, "key": "subagents-composer-toggle"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "subagents-hover": ("subagents-mixed", [{"t": 0.25, "type": "move", "key": "subagents-composer-toggle"}]),
    "subagents-transcript-expanded": ("subagents-mixed", [{"t": 0.25, "key": "subagent-0-batch-opencode-tool-explore"}, {"t": 0.5, "type": "move", "x": 0, "y": 0}]),
    "subagents-inspector": ("subagents-mixed", [{"t": 0.25, "key": "subagents-composer-inspect"}]),
    **{
        f"{prefix}subagents-detail": (f"{prefix}subagents-list", [
            {"t": 0.25, "key": "subagent-drawer-row-0-opencode-tool-layout"},
            {"t": 0.5, "type": "move", "x": 0, "y": 0},
        ]) for prefix in ("", "vercel-")
    },
    "subagent-visit": ("subagent-peek", [{"t": 0.25, "key": "subagent-open-0-opencode-tool-explore"}]),
    "subagent-return": ("subagent-peek", [
        {"t": 0.25, "key": "subagent-open-0-opencode-tool-explore"}, {"t": 0.6, "key": "subagent-parent"},
    ]),
    "composer-grow": ("composer-empty", [{"t": 0.15, "key": "live-draft-0"}, {"t": 0.25, "paste": "Keep the conversation visible above the editor.\nLet the draft grow naturally as I write.\nPreserve selection and undo history.\n\nReview the captured file snapshots before sending.\nUse the same syntax colours as the file viewer.\nKeep the toolbar quiet and compact.\n"}]),
    "composer-preview": ("composer-attachment-status", [{"t": 0.25, "key": "composer-attachment-source"}]),
    "expanded-image": ("composer-image-preview", [{"t": 0.25, "key": "media-expand"}]),
    "composer-paste-loading": ("composer-empty", [
        {"t": 0.15, "key": "live-draft-0"}, {"t": 0.3, "paste": "https://github.com/example/project/issues/42"},
        {"t": 0.4, "type": "move", "x": 0, "y": 0},
    ]),
    "composer-remove": ("composer-attachments", [{"t": 0.25, "key": "remove-attachment-source"}]),
    "context-session": ("", [{"t": 0.25, "type": "secondary-click", "key": "live-session-1"}]),
    "context-editor": ("", [{"t": 0.15, "key": "live-draft-0"}, {"t": 0.3, "type": "key", "name": "a", "cmd": True}, {"t": 0.45, "type": "secondary-click", "key": "live-draft-0"}]),
    "context-file": ("files", [{"t": 0.25, "type": "secondary-click", "key": "file-tree-Cargo.toml"}]),
    "session-hover": ("session", [{"t": 0.25, "type": "move", "key": "archive-session"}]),
    "stats-details": ("stats", [{"t": 0.25, "type": "scroll", "key": "command-results", "dy": -420, "dur": 0.2}]),
    "stats-projects": ("stats", [{"t": 0.25, "key": "stats-project-trigger"}]),
    "stats-providers": ("stats", [{"t": 0.25, "key": "stats-provider-trigger"}]),
    **{
        f"{prefix}usage-projects": (f"{prefix}stats", [
            {"t": 0.25, "key": "usage-cost"},
            {"t": 0.5, "key": "stats-project-trigger"},
            {"t": 0.75, "type": "move", "x": 0, "y": 0},
        ]) for prefix in ("", "vercel-")
    },
    **{
        f"{prefix}usage-{mode}": (f"{prefix}stats", [
            {"t": 0.25, "key": f"usage-{mode}"},
            {"t": 0.5, "type": "move", "x": 0, "y": 0},
        ])
        for prefix in ("", "vercel-") for mode in ("tokens", "cost", "limits")
    },
    "timeline-search": ("timeline", [{"t": 0.25, "key": "timeline-search"}, {"t": 0.3, "paste": "tab strip"}]),
    "timeline-bookmarks": ("vercel-timeline", [{"t": 0.25, "key": "timeline-filter-bookmarked"}, {"t": 0.5, "type": "move", "x": 0, "y": 0}]),
    "review-navigation": ("review", [{"t": 0.25, "key": "review-nav-toggle"}]),
    "review-thread-navigation": ("review", [
        {"t": 0.25, "key": "review-thread-prev"},
        {"t": 0.5, "type": "move", "x": 0, "y": 0},
    ]),
    "review-file-search": ("review", [
        {"t": 0.25, "type": "key", "name": "f", "cmd": True},
        {"t": 0.5, "paste": "renamed input"},
    ]),
    "review-split": ("review", [
        {"t": 0.25, "key": "review-split-right"},
        {"t": 0.52, "key": "review-composer-toggle"},
        {"t": 0.68, "key": "review-summary-input"},
        {"t": 0.78, "paste": "The draft now survives a workspace switch."},
    ]),
    "review-threads-overview": ("review-threads", [
        {"t": 0.3, "key": "review-tab-0"},
        {"t": 0.55, "type": "scroll", "key": "review-overview-scroll", "dy": -650, "dur": 0.2},
    ]),
    "review-line-comment": ("review", [
        {"t": 0.16, "type": "move", "key": "df0.o2/gutter/plus"},
        {"t": 0.3, "key": "df0.o2/gutter/plus"},
        {"t": 0.6, "paste": "Keep the fallback for a missing draft."},
    ]),
    "review-composer": ("review", [
        {"t": 0.08, "type": "move", "key": "df0.o2/gutter/plus"},
        {"t": 0.22, "key": "df0.o2/gutter/plus"},
        {"t": 0.32, "key": "review-line-input"}, {"t": 0.38, "paste": "Keep the fallback for a missing draft."},
        {"t": 0.46, "key": "review-queue-line"}, {"t": 0.7, "key": "review-composer-toggle"},
        {"t": 0.81, "key": "review-summary-input"}, {"t": 0.9, "paste": "The new reading position survives a refresh."},
    ]),
    "review-thread-reply": ("review", [{"t": 0.25, "key": "thread-reply-thread-0"}]),
    "home-empty-picker": ("home-empty", [{"t": 0.2, "key": "home-destination-trigger"}]),
    "clone-project": ("home-empty", [{"t": 0.2, "key": "home-clone"}, {"t": 0.35, "key": "clone-source"}, {"t": 0.4, "paste": "caelurium/caelum"}]),
    "shells-waiting-session": ("shells-many", [{"t": 0.25, "key": "live-session-1"}, {"t": 0.5, "type": "move", "x": 0, "y": 0}]),
    "shells-hide": ("shells-many", [{"t": 0.25, "key": "toggle-background-shells"}, {"t": 0.55, "type": "move", "x": 0, "y": 0}]),
    "shells-reopen": ("shells-collapsed", [{"t": 0.25, "key": "toggle-background-shells"}, {"t": 0.55, "type": "move", "x": 0, "y": 0}]),
    "shells-inspect": ("shells-many", [{"t": 0.25, "key": "toggle-shell-shell_fixture"}, {"t": 0.55, "type": "move", "x": 0, "y": 0}]),
    "shell-output-files": ("shells-with-files", [{"t": 0.4, "key": "toggle-shell-shell_fixture"}, {"t": 0.7, "type": "move", "x": 0, "y": 0}]),
    "composer-shell-commands": ("shells-many", [{"t": 0.15, "key": "live-draft-0"}, {"t": 0.25, "type": "key", "name": "a", "cmd": True}, {"t": 0.4, "paste": "/"}]),
    "vercel-select": ("settings", [{"t": 0.25, "key": "Dark theme-trigger"}, {"t": 0.5, "key": "option1"}]),
    **{
        f"vercel-{label}": ("vercel-settings", [
            {"t": 0.25, "key": f"settings-{page}"}, {"t": 0.5, "type": "move", "x": 0, "y": 0},
        ]) for label, page in (("providers", "providers"), ("notifications", "notifications"), ("storage", "worktrees"))
    },
    "patch-collapsed": ("vercel-patch-multi", [{"t": 0.25, "key": "tool-0-opencode-tool-patch"}]),
    "patch-expanded": ("vercel-patch-long", [{"t": 0.8, "key": "expand-patch-0-opencode-tool-patch"}]),
    "compaction-summary": ("compaction", [{"t": 0.25, "key": "compaction-0-opencode-compact"}]),
    "tool-error-expanded": ("tool-failure", [{"t": 0.25, "key": "tool-0-opencode-tool-run"}, {"t": 0.5, "type": "move", "x": 0, "y": 0}]),
    "work-fold-collapsed-hover": ("work-fold", [{"t": 0.7, "type": "move", "key": WORK_GROUP}]),
    "work-fold-codex-expanded": ("work-fold-codex", [
        {"t": 0.25, "key": "live-work-fold-codex-list"},
        {"t": 0.6, "type": "move", "x": 0, "y": 0},
    ]),
    "work-fold-fetch-steps": ("work-fold-fetch", [
        {"t": 0.25, "key": "live-work-fold-opencode-tool-read"},
        {"t": 0.6, "type": "move", "x": 0, "y": 0},
    ]),
    "work-fold-fetch-expanded": ("work-fold-fetch", [
        {"t": 0.25, "key": "live-work-fold-opencode-tool-read"},
        {"t": 0.65, "key": "tool-0-opencode-tool-docs"},
        {"t": 0.9, "type": "move", "x": 0, "y": 0},
    ]),
    "work-fold-hover": ("work-fold-expanded", [
        {"t": 0.15, "type": "scroll", "key": "live-transcript-0", "dy": 180, "dur": 0.15},
        {"t": 0.7, "type": "move", "key": WORK_GROUP},
    ]),
    "work-fold-live-hover": ("work-fold-live", [
        {"t": 0.25, "key": WORK_GROUP},
        {"t": 0.7, "type": "move", "key": WORK_GROUP},
    ]),
    "work-step-hover": ("work-fold-expanded", [
        {"t": 0.15, "type": "scroll", "key": "live-transcript-0", "dy": 180, "dur": 0.15},
        {"t": 0.7, "type": "move", "key": "tool-0-opencode-tool-read"},
    ]),
    "work-fold-exit-peaceful": ("work-fold-exit", [{"t": 0.1, "key": "workspace-trigger"}, {"t": 0.35, "key": "peaceful-mode-toggle"}, {"t": 0.5, "type": "move", "x": 0, "y": 0}]),
    "work-fold-off": ("work-fold-live", [
        {"t": 0.15, "key": "nav-settings"}, {"t": 0.35, "key": "settings-search"},
        {"t": 0.5, "paste": "group tool calls"}, {"t": 0.65, "type": "key", "name": "Enter"},
        {"t": 1.0, "key": "group-tool-calls-switch"}, {"t": 1.15, "type": "key", "name": "Escape"},
        {"t": 1.3, "type": "move", "x": 0, "y": 0},
    ]),
    "tool-output-full": ("tool-output-long", [{"t": 0.25, "key": "tool-output-0-opencode-tool-run-Output-expand"}]),
    "approval-floating-approve": ("approval-floating", [{"t": 0.3, "key": "floating-approval-approve"}]),
    "approval-floating-decided": ("approval-floating", [
        {"t": 0.2, "key": "nav-pull-requests"},
        {"t": 0.6, "key": "floating-approval-approve"},
        {"t": 0.8, "key": "floating-approval-deny"},
    ]),
}
scenes += ("worktree-create", "shell-output", "shells-many", "messages", "translucent", "archive", "overview", "overview-empty", "overview-blocked", "overview-long", "overview-stale")
scenes += ("composer-options", "composer-commands", "composer-long-command", "composer-split", "files-tabs", "files-chat", "files-image", "files-binary", "files-browse", "files-search", "tools-collapsed", "merge-ready", "merge-blocked", "merge-pending", "merge-conflicts", "merge-behind", "merge-draft", "merge-merged", "merge-closed")
scenes += ("terminal", "vercel-solo", "vercel-workspace", "thread-tabs", "thread-catchup", "thread-subagents")
scenes += ("merge-auto-enabled", "merge-auto-error")
scenes += ("overview-cached", "overview-image")
scenes += ("provider-timeout", "provider-rejection")
scenes += ("turn-summary", "turn-summary-compact", "message-actions", "steering")
scenes += ("overlapping-edits", "overlapping-edits-many")
scenes += ("work-fold", "work-fold-codex", "work-fold-expanded", "work-fold-live", "work-fold-failed", "work-fold-exit", "work-fold-fetch")
scenes += ("composer-skills",)
scenes += ("codex-skills", "antigravity-composer", "antigravity-settings")
scenes += ("shells-collapsed", "scheduled-watch", "vercel", "vercel-settings", "sidebar-projects")
scenes += ("shell-completed", "shell-output-completed", "shell-output-expired")
scenes += ("checkout-output",)
scenes += ("subagent-running", "subagent-completed", "subagent-failed", "subagent-peek", "subagents-mixed")
scenes += ("subagents-list", "vercel-subagents-list")
scenes += ("session-feed", "session-feed-details", "session-feed-child", "session-feed-current", "session-feed-empty", "session-feed-many", "session-feed-colours", "session-review-feedback")
scenes += ("conversation-overview",)
scenes += ("changes-projects",)
scenes += ("sidebar-worktrees", "sidebar-worktrees-many", "sidebar-worktrees-projects", "sidebar-worktrees-vercel", "worktrees-empty")
scenes += ("vercel-worktrees", "vercel-worktrees-empty", "worktree-manager", "worktree-discard")
scenes += ("automations", "vercel-automations", "automations-empty", "automations-editor", "automations-gate", "automations-attention", "automations-artifact", "automations-storage")
scenes += ("vercel-timeline",)
scenes += ("external-session",)
scenes += ("patch-short", "patch-long", "patch-multi", "vercel-patch-short", "vercel-patch-long", "vercel-patch-multi")
scenes += ("about-checking", "about-current", "about-update", "about-release", "about-ahead", "about-error", "vercel-about", "vercel-about-update")
scenes += ("tool-running", "tool-failure", "compaction", "compaction-running", "compaction-empty", "compaction-error", "compaction-interrupted", "vercel-compaction")
scenes += ("tool-output-long", "vercel-tool-output-long", "tool-search", "vercel-tools")
scenes += ("composer-empty", "composer-voice", "composer-multiline", "composer-queued", "composer-queue-error", "composer-attachments")
scenes += ("composer-long", "composer-attachment-status", "composer-attachment-preview", "composer-image-preview")
scenes += ("composer-paste", "performance", "monitor-session", "monitor-workspace", "monitor-delivery")
scenes += ("models-settings", "provider-agents", "vercel-models")
scenes += ("fork",)
scenes += ("checkpoints", "handoff")
scenes += ("remote-working", "remote-creating", "remote-setup-failed", "remote-stopped")
scenes += ("remote-machine", "remote-changes", "remote-picker", "remote-settings", "vercel-remote-settings", "remote-create")
scenes += ("ssh-machines", "ssh-machine-form", "ssh-machine-detail", "ssh-machine-forget", "ssh-checkout-picker", "ssh-opencode-v1", "ssh-archive", "ssh-delete", "ssh-sidebar")
scenes += ("native-connected", "native-offline", "native-auth")
scenes += ("remote-runner", "remote-login", "remote-login-error")
scenes += ("edit-branch", "rewind-checkpoint", "rename-session")
scenes += ("remote-handoff",)
scenes += ("home", "home-empty", "home-draft", "home-projects")
scenes += ("approval-rules", "approval-floating", "approval-antigravity", "prompt-templates")
scenes += ("update-downloading", "update-verifying", "update-preparing", "update-cancelling", "update-failed", "update-success")
scenes += ("mermaid", "mermaid-architecture", "mermaid-sequence", "mermaid-fallback", "markdown-preview")
scenes += ("math", "vercel-math")
scenes += ("diagram-inspector",)
scenes += ("density-comfortable", "density-compact", "density-relaxed")


class Expect(NamedTuple):
    """What a settled native preview must show in its element tree."""

    roles: tuple[tuple[str, str], ...] = ()
    source: str | None = None
    texts: tuple[str, ...] = ()
    collapsed: str | None = None


MERMAID = (("figure", "Mermaid"), ("img", "Mermaid diagram"))
MATH = (
    ("img", r"e^{i\theta} = \cos\theta + i\sin\theta"),
    ("img", r"R(\pi) = \begin{pmatrix}-1 & 0 \\ 0 & -1\end{pmatrix}"),
)
CHAT_TABS = (("tab", "Workshop notes for the next release"), ("tab", "Weekly release notes"))
FALLBACK_SOURCE = "flowchart LR\n  A -->"
FILE_IMAGE = "black-hole-ascii-dark-background.png"
EXPECTATIONS = {
    **{
        f"{prefix}selection": Expect((("toolbar", "Text selection"), ("button", "Quote in prompt")))
        for prefix in ("", "vercel-")
    },
    "codex-skills": Expect(texts=("Skills", "$review")),
    "composer-fast-mode": Expect((("switch", "Fast mode"),), texts=("· High · Fast",)),
    "composer-fast": Expect(texts=("· High · Fast",)),
    "remote-project-choice": Expect(texts=("Empty workspace", "Open project folder…")),
    "remote-empty-workspace": Expect(texts=("Empty workspace", "Harness", "Create VM")),
    "terminal-single": Expect((("tab", "Terminal 1"), ("log", "Terminal output")), texts=("$ git status",)),
    "composer": Expect(texts=("Gemini 3 Pro",), collapsed="model-trigger"),
    "vm-first-effort": Expect(texts=("Example Reasoner", "· High"), collapsed="vm-model-trigger"),
    "model-hover": Expect(texts=("MiniMax M2",)),
    "models-connection": Expect(texts=("Kimi K2.5", "MiniMax M2")),
    "models-search": Expect(texts=("Kimi K2.5", "Kimi K2 Thinking")),
    **{
        f"{prefix}{label}": expect
        for prefix in ("", "vercel-")
        for label, expect in (
            ("models", Expect((("radiogroup", "Reasoning effort"), ("tab", "Codex")), texts=("Reasoning", "GPT-5.4"))),
            ("models-favorites", Expect(texts=("GPT-5.3 Codex", "Kimi K2.5"))),
            ("composer-single-agent", Expect(texts=("GPT-5.3 Codex", "Medium"), collapsed="model-trigger")),
            ("composer-multi-agent", Expect(texts=("Build", "GPT-5.4", "High"), collapsed="model-trigger")),
        )
    },
    "composer-agent": Expect((("option", "Build"), ("option", "Plan"), ("option", "Orchestrator"))),
    "composer-queue-expanded": Expect((("region", "Queued messages"), ("button", "Pause queue"))),
    "composer-queue-hover": Expect((("region", "Queued messages"), ("button", "Move queued message earlier"))),
    "composer-queue-retry": Expect((("button", "Retry now"), ("button", "Switch model"), ("button", "Cancel"))),
    "composer-inbox-expanded": Expect((("region", "Queued messages"), ("button", "7 queued"))),
    "composer-inbox-scrolled": Expect((("button", "7 queued"),), texts=("Summarize the changes for the pull request.",)),
    "shells": Expect((("button", "cargo test --workspace"),), collapsed="toggle-shell-shell_fixture"),
    "shells-hide": Expect((("button", "8 background commands"),), collapsed="toggle-background-shells"),
    "shells-reopen": Expect((("button", "8 background commands"), ("button", "cargo test --workspace"))),
    "shells-inspect": Expect((("button", "8 background commands"), ("region", "Command output"), ("textbox", "Message"))),
    "shell-output": Expect((("region", "Command output"), ("button", "Stop background command"), ("textbox", "Message"))),
    "shell-output-files": Expect((("region", "Command output"), ("textbox", "Message")), texts=("main.rs",)),
    "shell-output-completed": Expect((("region", "Command output"), ("textbox", "Message")), texts=("Finished", "162 passed")),
    "shell-output-expired": Expect(
        (("region", "Command output"), ("button", "Copy command output")),
        texts=("nova run", "Exit unknown", "test workspace::background_output ... ok"),
    ),
    # Let Home's background decode during real frames, as it does at launch.
    "home": Expect((("image", "Caelum"), ("form", "Start a new session"))),
    "home-all-projects": Expect((("form", "Start a new session"), ("button", "Chats"), ("button", "rune threads"))),
    "sidebar-chats": Expect((("button", "Chats"), ("button", "New chat")), texts=("Chats", "Workshop notes")),
    "home-empty": Expect((("image", "Caelum"), ("textbox", "Home message"), ("button", "Clone repository…"))),
    "home-empty-picker": Expect((("button", "No project"), ("button", "Open folder…"))),
    "provider-error": Expect((("button", "Copy"), ("button", "Refresh")), texts=("npm i -g @openai/codex && codex login",)),
    "home-draft": Expect((("button", "Remove src/workspace.rs"),), texts=("Help me make a little room",)),
    "home-continue-on-vm": Expect(
        (("region", "Continue on VM"), ("button", "Home draft"), ("button", "Refine the session workspace")),
    ),
    "home-projects": Expect((("dialog", "Choose a destination"), ("button", "Use project caelum for this draft"))),
    "thread-tabs": Expect((("button", "All projects, switch project, current: caelum"),), texts=("Search", "work/session-4")),
    "subagents-expanded": Expect((("region", "Active subagents"), ("button", "Inspect all")), texts=("7 running · 1 completed",)),
    "subagents-scrolled": Expect((("region", "Active subagents"), ("button", "Open subagent Check router retries"))),
    **{
        f"{prefix}subagents-{view}": expect
        for prefix in ("", "vercel-")
        for view, expect in (
            ("list", Expect((("tab", "Subagents"), ("button", "Inspect subagent Repo layout recon")),
                            texts=("2 done · 2 subagents", "13s", "5s", "Claude Sonnet 4.6 · Run make check"))),
            ("detail", Expect((("tab", "Subagents"), ("tab", "Repo layout recon"), ("button", "Back to subagents"),
                               ("button", "Task"), ("button", "2 reads · 1 tool call"), ("button", "Open session")),
                              texts=("From event to screen", "Both the desktop app and the CLI use it.", "Completed in 13s"),
                              collapsed="subagent-detail-prompt")),
        )
    },
    "thread-subagents": Expect((("button", "2 queued"), ("button", "Stop all")), texts=("1 waiting · 6 running",)),
    "thread-subagents-expanded": Expect(
        (("region", "Active subagents"), ("button", "2 queued"), ("button", "Open subagent Check router retries")),
        texts=("1 waiting · 6 running", "Waiting"),
    ),
    "thread-catchup": Expect(texts=("New since 19:42", "Review", "2m ago", "Build · 14.0s")),
    "thread-chats": Expect((("button", "New chat"), *CHAT_TABS)),
    "thread-chats-home": Expect((("form", "Start a new session"), *CHAT_TABS)),
    "thread-switcher": Expect((("menu", "Open threads"), ("menuitemcheckbox", "Keep keyboard focus in the editor"))),
    "recent-threads": Expect((("listbox", "Recent sessions"),), texts=("Checking chart contrast in dark mode",)),
    "session-focus-model": Expect((("dialog", "Choose model"),), texts=("Provider titles", "Local machine")),
    "ssh-providers": Expect(texts=("Remote (SSH) · build-box · /srv/caelum", "Session titles and progress")),
    "ssh-provider-scope": Expect((("listbox", "Provider scope"), ("option", "Local machine"), ("option", "Remote (SSH) · build-box · /srv/caelum"))),
    "vm-providers": Expect(texts=("Remote (VM) · dev-01 · /home/user/project", "Session titles and progress")),
    "sidebar-provider-error": Expect((("button", "Settings"),)),
    "thread-preview": Expect((("tooltip", "Ship the refreshed landing page"),), texts=("Thinking…",)),
    "split-switcher": Expect((("menu", "Split panes"), ("menuitemcheckbox", "Review keyboard navigation"), ("menuitemcheckbox", "Keep keyboard focus in the editor"))),
    "split-overview": Expect((("region", "Overview"), ("region", "Conversation")), texts=("review", "Review keyboard navigation")),
    "command-palette": Expect(texts=("Command palette", "New session", "New session in…", "New chat", "Recent sessions", "rune · fix/editor-focus · Codex")),
    "command-search": Expect((("button", "Check the desktop build"),), texts=("build-box · /srv/caelum · main · Codex",)),
    "command-empty": Expect((("status", "No matching results"),)),
    "command-pr": Expect(texts=("#42 Keep keyboard focus in the editor", "rune · into main", "website · into main")),
    "review-split": Expect((("region", "Review summary"),), texts=("The draft now survives a workspace switch.",)),
    "review-file-search": Expect((("button", "src/composer.rs"), ("button", "Clear search")), texts=("renamed input", "renamed from src/input.rs")),
    "review-thread-navigation": Expect(
        (("button", "Next thread"), ("button", "Line 3 thread by reviewer"), ("button", "Collapse resolved thread")),
        texts=("Thread 2 of 2", "Reading position now survives refresh. Looks good."),
    ),
    "command-split": Expect((("button", "Overview"),), texts=("Open below", "rune / key-navigation", "fix/key-navigation · /worktrees/rune/key-navigation")),
    "split-side-question": Expect(
        (("region", "Side question"), ("tab", "Send to secondary pane: Review keyboard navigation")),
        texts=("Which shortcut takes me back to the first pane?",),
    ),
    "file-switcher": Expect((("menu", "Open files"), ("menuitemcheckbox", "independent_session_workspace.rs"))),
    "files-tree": Expect((("tree", "Project files"), ("treeitem", "src/main.rs"), ("separator", "Resize file tree")), texts=("workspace.rs", "M")),
    "files-chat": Expect((("document", "Rendered /tmp/workshop.md"), ("button", "Close /tmp/workshop.md")), texts=("Friday workshop",)),
    "files-binary": Expect((("tab", "assets/data.bin"),), texts=("First 1024 of 4096 bytes",)),
    "files-image": Expect(
        (("treeitem", f"assets/{FILE_IMAGE}"), ("tab", "src/main.rs"), ("tab", f"assets/{FILE_IMAGE}"),
         ("img", FILE_IMAGE), ("group", "Zoom"), ("button", "Expand")),
    ),
    "files-browse": Expect((("tree", "Project files"), ("treeitem", "apps/desktop/src/panels/files/tree.rs")), texts=("preview.rs", "M", "A")),
    "files-search": Expect((("button", "src/main.rs:7"), ("button", "Clear search")), texts=("Workspace::restore",)),
    "vm-session-sidebar": Expect(
        # Unsent drafts are tabs; only the earlier conversation belongs in the feed.
        (("tab", "New VM session"), ("listitem", "Add a health check and show me the changes."))
    ),
    "worktree-manager": Expect(
        (("button", "Actions for caelum-native"), ("button", "Actions for caelum-providers")),
        texts=("1 working", "1 queued"),
    ),
    "worktree-discard": Expect(
        (("dialog", "Delete worktree?"), ("button", "Cancel"), ("button", "Discard and delete")),
        texts=("feat/native · branch and commits kept", "untracked files and ignored files"),
    ),
    "ssh-checkout-picker": Expect(
        (("textbox", "Checkout folder or Git URL"), ("button", "Browse…"), ("button", "Create checkout"), ("button", "Open /srv/caelum with Codex")),
        texts=("Open SSH checkout", "build-box", "Default workspace"),
    ),
    "models-saved": Expect(texts=("Saved as default", "GPT-5.4")),
    "provider-agents": Expect(
        (("button", "Refresh provider status"), ("switch", "Orchestrator subagent")),
        texts=("GPT-6 Luna", "Build", "Extra high", "General", "Explore", "Orchestrator", "DeepSeek V4.1 Flash 1017", "GPT-6.3 Astra", "Maximum"),
    ),
    "provider-agent-effort": Expect((("listbox", "Explore subagent effort"), ("option", "Maximum"))),
    "provider-orchestrator-off": Expect((("switch", "Orchestrator subagent"),), texts=("General", "Explore", "Orchestrator")),
    "launcher-search": Expect(texts=("New session", "key-navigation", "fix/key-navigation")),
    "ssh-settings-search": Expect(texts=("build-box", "SSH · dev@build-box.local:2222 · /srv/caelum")),
    "ssh-project-target": Expect(texts=("Machine", "Local machine", "Clone repo · dev@build-box.local", "Branches & worktrees")),
    "ssh-sidebar": Expect(texts=("build-box", "navigation", "fix/tabs", "feat/search")),
    "ssh-clone": Expect((("textbox", "Checkout folder or Git URL"), ("button", "Clone repository"))),
    "ssh-active-target": Expect(texts=("Machine stats…", "Branches & worktrees", "New worktree…", "/srv/caelum", "fix/navigation")),
    "ssh-folder-search": Expect((("textbox", "Filter folders"), ("button", "Parent folder")), texts=("caelum-desktop", "caelum-web")),
    "ssh-target-search": Expect(texts=("Branches & worktrees", "feat/sidebar-search", "/srv/worktrees/sidebar-search", "fix/sidebar-focus", "fix/sidebar-scroll")),
    "ssh-archive": Expect((("button", "Undo"),), texts=("Session archived on build-box", "Check the desktop build")),
    "ssh-delete": Expect((("button", "Delete permanently"),), texts=("“Check the desktop build” on build-box", "OpenCode history")),
    "ssh-opencode-v1": Expect(
        (("button", "Retry"),),
        texts=("Connect OpenCode", "Upgrade OpenCode to v2 on dev@build-box.local."),
    ),
    "ssh-stats-details": Expect(texts=("Machine stats", "CPU", "38%", "Memory", "18.4 / 64.0 GB", "/srv/caelum")),
    "ssh-stats-settings": Expect(texts=("Remote machines", "CPU", "38%", "Memory", "18.4 / 64.0 GB", "Saved checkouts")),
    "ssh-new-worktree": Expect(
        (("textbox", "New branch"), ("button", "Create worktree")),
        texts=("caelum · build-box · Codex", "/home/dev/.caelum/worktrees/ssh-"),
    ),
    "approval-antigravity": Expect(
        (("button", "Allow once"), ("button", "Always allow"), ("button", "Deny"))
    ),
    "approval-floating": Expect(
        (("alertdialog", "Approval needed"), ("button", "Allow once"), ("button", "Deny"))
    ),
    "approval-floating-approve": Expect(
        (("alertdialog", "Approval needed"), ("button", "Allow once"), ("button", "Deny")),
        texts=("cargo clippy -p rune --lib -- -D warnings",),
    ),
    "approval-floating-decided": Expect(
        (
            ("region", "Pull requests"),
            ("alertdialog", "Approval needed"),
            ("button", "Allow once"),
            ("button", "Deny"),
        ),
        texts=(
            "cargo test -p rune --lib keyboard_focus -- --nocapture",
            "Waiting for the current decision.",
            "No open pull requests",
        ),
    ),
    "session-feed-details": Expect(
        texts=("2 queued", "Draft", "Keyboard focus stays in the editor when switching tabs.", "Checking mobile navigation", "Reading…"),
    ),
    "session-projects": Expect(texts=("rune +2", "website · read only", "Save as group…")),
    "session-add-projects": Expect(texts=("Session projects", "Open another folder…")),
    "session-save-group": Expect(texts=("Save group",)),
    "changes-projects": Expect(texts=("nova", "conflux", "Cargo.toml")),
    "session-feed-search": Expect(
        (("listitem", "Keep keyboard focus in the editor"),),
        texts=("Keep keyboard focus in the editor",),
    ),
    "session-feed-group-collapsed": Expect(
        (("button", "rune threads"), ("button", "Close project rune")),
        collapsed="thread-group-project-/projects/rune",
    ),
    "session-feed-reorder": Expect(
        (("menuitem", "Move project up"), ("menuitem", "Move project down"),
         ("menuitem", "Sort projects by activity"), ("menuitem", "Close project")),
    ),
    "session-feed-pr": Expect(
        (("tab", "Overview"), ("tab", "Files changed (12)")),
        texts=("Refine session navigation", "Changes requested"),
    ),
    "conversation-overview": Expect(
        (("button", "Unread 1"),),
        texts=("All three providers now keep their own session and model defaults.",),
    ),
    **{
        f"{prefix}usage-{mode}": Expect((("button", "Close Usage"),), texts=("Usage", "Cost", "Tokens", "Limits", *labels))
        for prefix in ("", "vercel-") for mode, labels in (
            ("tokens", ("Daily processed tokens", "9.13B")),
            ("cost", ("Daily cost", "$2,902.90")),
            ("limits", ("Go session", "Go weekly", "Go monthly", "Gemini")),
        )
    },
    **{
        f"{prefix}usage-projects": Expect(
            (("listbox", "Usage project"), ("option", "All projects"), ("option", "rune")),
            texts=("Daily cost", "caelum", "website", "developer-tools"),
        ) for prefix in ("", "vercel-")
    },
    "native-auth": Expect((("button", "Open Boat"),), texts=("Codex sign-in rejected on this VM (401)",)),
    "overview-sidebar": Expect(
        (("navigation", "Workspace navigation"), ("separator", "Resize sidebar"), ("region", "Overview")),
        texts=("Worktrees", "Waiting for you"),
    ),
    "overview-sidebar-folded": Expect(
        (("button", "rune threads"), ("button", "website threads")),
        collapsed="thread-group-project-/projects/website",
    ),
    "overview-search": Expect((("button", "Clear search"),), texts=("build-box · /srv/caelum · main",)),
    "overview-archive": Expect((("button", "Show active sessions"),), texts=("Archived", "build-box · /srv/caelum")),
    "overview-worktree-search": Expect(texts=("New worktree", "fix/key-navigation")),
    "overview-pr-search": Expect(texts=("Keep keyboard focus in the editor", "rune", "#42")),
    **{
        f"{prefix}overview-pr-{mode}": Expect((("region", "Pull requests"),), texts=("Pull requests", *texts))
        for prefix in ("", "vercel-") for mode, texts in (
            ("list", ("Open · 3", "Draft · 1", "Updated")),
            ("preview", ("Session navigation", "All checks passed", "Session", "Native interactions")),
            ("worktree", ("Session navigation", "Worktree", "All checks passed")),
            ("blocked", ("Session navigation", "Changes requested", "1 check failed", "Failed")),
            ("files", ("Review", "workspace.rs", "composer.rs")),
            ("checks", ("1 check failed", "Logs", "Cancelled", "Passed")),
        )
    },
    "overview-review": Expect(texts=("Restore session context on tab switch", "feat/session-navigation", "src/workspace.rs")),
    "overview-image": Expect((("link", "Starry Columns background"),), texts=("Description", "1 cancelled · 2 passed")),
    "check-details": Expect((("button", "Logs"), ("button", "Fix in child session")), texts=("1 failed · 1 running · 1 cancelled · 1 passed", "Previous build")),
    "project-switcher": Expect(
        (("dialog", "Projects"), ("button", "Open project caelum"), ("button", "Open project rune"),
         ("button", "Show 15 worktrees for caelum"), ("button", "Open project website"),
         ("button", "Close project caelum")),
    ),
    "project-switcher-menu": Expect(
        (("menu", "Project management"), ("menuitem", "Open folder…"), ("menuitem", "Remote machine settings…")),
    ),
    "project-switcher-search": Expect(
        (("heading", "rune"), ("button", "Open worktree key-navigation")), texts=("fix/key-navigation",),
    ),
    "ssh-launcher-search": Expect((("button", "Choose a checkout on build-box"),), texts=("New session", "/srv/caelum")),
    "ssh-launcher-match": Expect((("button", "Open /srv/caelum with Codex"),), texts=("Saved checkouts", "feat/desktop")),
    "timeline-search": Expect(texts=("The tab strip now restores the selected thread.", "continue")),
    "vercel-timeline": Expect((("button", "Earlier turns"),), texts=("5 turns", "Error", "Running", "Updated the sidebar in PR #42.")),
    "timeline-bookmarks": Expect((("button", "Show all turns"),), texts=("2 bookmarks", "Updated the sidebar in PR #42.")),
    **{
        f"{prefix}settings-automations": Expect((("tab", "Automations"), ("tab", "Inbox"), ("button", "New automation")))
        for prefix in ("", "vercel-")
    },
    "automations-create": Expect((("form", "New automation"),)),
    "automations-empty-inbox": Expect((("button", "New automation"),), texts=("No automations yet",)),
    "automations-cleanup": Expect(texts=("Remove 1 · 42.0 MiB", "Orphan", "Kept: Contains changes")),
    "automations-storage": Expect(texts=("2 checkouts · 59.0 MiB", "Review cleanup")),
    "automations-starter": Expect((("form", "New automation"), ("combobox", "Repeat"))),
    "automations-cause": Expect(texts=("Run details", "locked by another checkout")),
    "automations-history": Expect((("tab", "Inbox"), ("button", "Nightly dependency audit"))),
    "automations-missing": Expect((("button", "Dismiss"),), texts=("No local transcript or patch",)),
    "automations-repeat": Expect((("option", "Custom cron"), ("option", "Sundays"))),
    "automations-edit": Expect((("form", "Edit automation"),)),
    "automations": Expect((
        ("button", "New automation"),
        ("button", "Run Nightly dependency audit now"),
    )),
    "automations-attention": Expect((
        ("tab", "Manage"),
        ("button", "Nightly VM audit"),
    )),
    "diagram-inspector": Expect((("region", "Mermaid diagram"), ("img", "Mermaid diagram"))),
    "mermaid": Expect(MERMAID),
    "mermaid-architecture": Expect(MERMAID),
    "mermaid-sequence": Expect(MERMAID),
    "mermaid-fallback": Expect(source=FALLBACK_SOURCE),
    "markdown-preview": Expect(MERMAID),
    "math": Expect(MATH),
    "vercel-math": Expect(MATH),
    "work-fold": Expect((("button", "1 thought · 1 read · 2 tool calls"),), texts=("1m 13s",)),
    "work-fold-codex": Expect((("button", "12 reads · 4 tool calls"),), texts=("Running cargo test",), collapsed="live-work-fold-codex-list"),
    "work-fold-codex-expanded": Expect((("button", "Search retry"), ("button", "MCP docs/lookup"))),
    "work-fold-fetch": Expect((("button", "1 read · 3 fetches"),), texts=("Fetching docs.rs", "1 failed"), collapsed="live-work-fold-opencode-tool-read"),
    "work-fold-fetch-steps": Expect((("button", "Fetch docs.rs/tokio/latest/tokio"),), texts=("Fetching", "Failed")),
    "work-fold-fetch-expanded": Expect((("button", "Copy URL"),), texts=("https://docs.rs/tokio/latest/tokio/?search=", "HTTP 200", "Timers")),
    "work-fold-expanded": Expect((("button", "1 thought · 1 read · 2 tool calls"), ("button", "Read src/retry.rs"))),
    "work-fold-live": Expect((("button", "1 thought · 2 reads · 3 tool calls"),), texts=("Running cargo test --workspace",), collapsed=WORK_GROUP),
    "work-fold-live-hover": Expect((("button", "1 thought · 2 reads · 3 tool calls"), ("button", "Read src/retry.rs")), texts=("Running cargo test --workspace",)),
    "work-fold-failed": Expect((("button", "1 thought · 1 read · 3 tool calls"),), texts=("2 failed", "59.0s")),
    "work-fold-off": Expect((("button", "Run cargo test --workspace"),), texts=("Running retry tests",)),
    "settings-search-grouping": Expect((("switch", "Group tool calls and thoughts"),)),
    "work-fold-exit": Expect((("button", "1 thought · 1 read · 2 tool calls"),), texts=("1 failed",), collapsed=WORK_GROUP),
    "work-fold-exit-peaceful": Expect((("button", "Run python3 -c …"),), texts=("Failed · exit 1", "48.0s")),
    "vm-work": Expect((("button", "1 thought · 1 read · 1 tool call"),), collapsed="vm-work-checkout-example-summary"),
    "vm-work-expanded": Expect((("button", "Reasoning summary"), ("button", "Bash · Completed"))),
}
# A cold font cache can outlast the first snapshot even with Rune's layout settling.
READINESS_AT = ("1.6", "3.2", "6.4")


class NotReady(ValueError):
    """The capture succeeded but the expected content was not visible."""


def changed_labels(base, checkout=root):
    """Use the PR preview map, including local edits and new source files."""
    def git(*args):
        return subprocess.check_output(["git", *args], cwd=checkout)

    revision = git("rev-parse", "--verify", "--end-of-options", f"{base}^{{commit}}").strip()
    tracked = git("diff", "--merge-base", "--name-only", "--no-renames", "-z", revision, "--")
    new = git("ls-files", "--others", "--exclude-standard", "-z")
    paths = [os.fsdecode(path) for path in (tracked + new).split(b"\0") if path]
    # An empty --only list would silently request the entire catalogue.
    return scope(paths)["previews"].split() or SMOKE


def capture_plan(binary, output, only=()):
    labels = (*scenes, *interactions)
    unknown = sorted(set(only) - set(labels))
    if unknown:
        raise ValueError(f"Unknown preview labels: {', '.join(unknown)}")
    plan = []
    for theme in ("dark", "light"):
        for compact in (False, True):
            for label in labels:
                if only and label not in only:
                    continue
                scene, events = interactions.get(label, (label, None))
                if compact and label in ("overview-approval", "overview-unread"):
                    # The single-column list starts without a selection.
                    events = [*events, {"t": 0.55, "type": "key", "name": "Down"}]
                if not compact and label.removeprefix("vercel-") == "overview-pr-list":
                    events = [events[0], {"t": 0.65, "key": "overview-preview-close"}, *events[1:]]
                if compact and label.removeprefix("vercel-") in (
                    "overview-pr-preview", "overview-pr-worktree", "overview-pr-blocked", "overview-pr-files", "overview-pr-checks",
                ):
                    # Drill into the sole matching row on a single-column window.
                    events = [events[0], {"t": 0.45, "paste": "#95"}, {"t": 0.65, "key": "overview-prs"}, *events[1:]]
                # The side-by-side layout is available only when both columns fit.
                if compact and label in ("review-split", "split-overview"):
                    events = events[1:]
                # The inspector starts with the sidebar tucked away on small windows.
                if compact and label in ("window-chrome", "window-chrome-collapsed"):
                    events = [{"t": 0.25, "key": "sidebar-toggle"}] if label == "window-chrome" else []
                name = f"rune-{theme}" + (f"-{label}" if label else "") + ("-small" if compact else "")
                script = output / f"{name}-input.json"
                command = [
                    str(binary), "--design-fixture", "--theme", theme,
                    *(["--chrome"] if label in ("window-chrome", "window-chrome-collapsed") else []),
                    "--scale", "1", "--at", "1.8" if label in ("patch-expanded", "thread-pins") else "1", "--size",
                    "800x620" if compact or scene in ("compact", "crowded") else
                    "1000x800" if label == "thread-switcher" else
                    "1120x800" if label.removeprefix("vercel-") == "overview-pr-worktree" else
                    "1600x950" if label in ("conversation-overview-idle", "overview-sidebar") else
                    "1512x982" if scene == "thread-subagents" else
                    "1512x950" if scene in ("thread-tabs", "thread-catchup") else "1280x1000",
                    *(["--scene", scene] if scene else []),
                    "--snap", str(output / f"{name}.png"),
                    "--tree", str(output / f"{name}.json"),
                    *(["--script", str(script)] if events else []),
                ]
                expect = EXPECTATIONS.get(label, EXPECTATIONS.get(scene))
                if not compact and label == "conversation-overview":
                    expect = Expect((("button", "Open session"),), texts=("Should a manual disconnect stop automatic retries?", "Yes · No"))
                if not compact and label == "overview-approval":
                    expect = Expect((("button", "Allow similar in session"),), texts=("Working directory: /projects/website",))
                if not compact and label == "overview-unread":
                    expect = Expect((("button", "Mark read"),), texts=("Check that switching providers", "Latest reply", "Edited files · 2"))
                if expect:
                    # Advance Rune's virtual clock first. Only spend wall time on
                    # asynchronous content if the resulting tree isn't ready.
                    command[command.index("--at") + 1] = READINESS_AT[0]
                    command.append("--settle")
                plan.append((name, command, events, expect))
    return plan


def visible(element):
    rect = element.get("rect")
    return (
        isinstance(rect, list)
        and len(rect) == 4
        and rect[2] > 0
        and rect[3] > 0
        and element.get("opacity", 1.0) > 0
    )


def check_expectations(tree, expect):
    if expect is None:
        return
    elements = tree.get("elements") if isinstance(tree, dict) else None
    if not isinstance(elements, list):
        raise ValueError("native preview is not settled: tree has no elements")
    for role, label in expect.roles:
        if not any(
            (element.get("role"), element.get("label")) == (role, label)
            and visible(element)
            for element in elements
        ):
            raise NotReady(f"native preview is not settled: no visible {role} {label!r}")
    for text in expect.texts:
        if not any(
            text in (element.get("text") or "") and visible(element)
            for element in elements
        ):
            raise NotReady(f"native preview is not settled: no visible text {text!r}")
    if expect.collapsed and not any(
        e.get("key") == expect.collapsed and e.get("expanded") is False and visible(e)
        for e in elements
    ):
        raise NotReady(f"native preview is not settled: {expect.collapsed!r} is not folded")
    if expect.source and (
        not any(
            element.get("role") == "code" and visible(element)
            for element in elements
        )
        or not any(
            expect.source in (element.get("text") or "") and visible(element)
            for element in elements
        )
    ):
        raise NotReady("native preview is not settled: raw source block is missing")


def check_window_chrome(tree, collapsed, diagnostics):
    """Check the whole navigator: Rune's traffic-light report only covers controls."""
    if sys.platform == "darwin" and "rune: chrome: traffic lights at " not in diagnostics:
        raise ValueError("Missing native traffic-light geometry")
    if " overlaps the traffic lights at " in diagnostics:
        raise ValueError("Titlebar control overlaps the native traffic lights")
    elements = [e for e in tree["elements"] if visible(e)]
    titlebars = [e for e in elements if e.get("key") == "workspace-titlebar"]
    if len(titlebars) != 1:
        raise ValueError(f"Expected one workspace titlebar, found {len(titlebars)}")
    toggles = [e for e in elements if e.get("key") == "sidebar-toggle" and not e.get("inert")]
    if len(toggles) != 1 or toggles[0].get("expanded") != (not collapsed):
        raise ValueError("Sidebar toggle did not reach the expected state")
    _, y, _, height = titlebars[0]["rect"]
    nav = [e for e in elements if e.get("key") == "sidebar-navigation"]
    if len(nav) != int(not collapsed):
        raise ValueError("Workspace navigation does not match the sidebar visibility")
    for e in nav:
        if e["rect"][1] < y + height - 0.5:
            raise ValueError(f"{e['key']} crosses the titlebar")
    for destination in ("Home", "Pull requests"):
        controls = [e for e in elements if e.get("label") == destination
                    and e.get("role") in ("tab", "button", "link") and not e.get("inert")]
        if len(controls) != 1:
            raise ValueError(f"Expected a single {destination} destination, found {len(controls)}")


def check_turn_summary(tree, events):
    toggle_key = "turn-summary-toggle-0-reply"
    file_key = "turn-summary-file-0-reply-0"
    clicked = {event.get("key") for event in events or () if event.get("type") != "move"}
    elements = {e["key"]: e for e in tree["elements"] if e.get("key") and visible(e)}
    if file_key in clicked or "turn-summary-review-0-reply" in clicked:
        diff = elements.get("recorded-diff")
        if not diff or "workspace-back" not in elements or "changes-diff" in elements:
            raise ValueError("Recorded edits should open in their own review surface")
        if file_key in clicked:
            if "recorded-attach" not in elements or "recorded-expand" not in elements:
                raise ValueError("A recorded file must offer attachment and full review")
        elif not all(f"recorded-file-{i}" in elements for i in range(3)):
            raise ValueError("Turn review must contain all three files")
        return
    if not clicked.issubset({toggle_key, file_key}):
        return  # Other actions can navigate away from the turn.
    summary = elements.get("turn-summary-0-reply")
    if not summary or summary.get("borderColor", "#00000000")[-2:] != "00":
        raise ValueError("Expected a visible, borderless turn edit summary")
    if (elements.get(toggle_key, {}).get("expanded") != (toggle_key in clicked)
            or (file_key in elements) != (toggle_key in clicked)
            or "recorded-diff" in elements):
        raise ValueError("Turn summary did not show the expected files or recorded diff")


def capture_one(item, output, timeout):
    name, command, events, expect = item
    started = time.perf_counter()
    logs = []
    error = None
    schedule = READINESS_AT if expect else (None,)
    attempt = 0
    try:
        for suffix in (".log", "-input.json"):
            (output / f"{name}{suffix}").unlink(missing_ok=True)
        if events:
            (output / f"{name}-input.json").write_text(json.dumps(events))
        for attempt, at in enumerate(schedule, 1):
            attempt_command = command.copy()
            if at is not None:
                attempt_command[attempt_command.index("--at") + 1] = at
                if attempt > 1:
                    attempt_command.append("--realtime")
            # Never let a retry pass on the previous attempt's tree or image.
            for suffix in (".png", ".json"):
                (output / f"{name}{suffix}").unlink(missing_ok=True)
            heading = "" if at is None else f"attempt {attempt}/{len(schedule)} at {at}s\n"
            try:
                result = subprocess.run(
                    attempt_command, cwd=root, capture_output=True, text=True, timeout=timeout
                )
            except subprocess.TimeoutExpired as failure:
                diagnostic = (failure.stdout or b"").decode(errors="replace") + (
                    failure.stderr or b""
                ).decode(errors="replace")
                logs.append(f"{heading}{diagnostic}".rstrip())
                raise
            logs.append(f"{heading}{result.stdout}{result.stderr}".rstrip())
            result.check_returncode()
            with (output / f"{name}.png").open("rb") as image:
                if image.read(8) != b"\x89PNG\r\n\x1a\n":
                    raise ValueError("Missing or invalid PNG")
            try:
                tree = json.loads((output / f"{name}.json").read_text())
                check_expectations(tree, expect)
                if "--chrome" in command:
                    check_window_chrome(tree, "window-chrome-collapsed" in name, result.stderr)
                if "--scene" in command and command[command.index("--scene") + 1] == "turn-summary":
                    check_turn_summary(tree, events)
            except NotReady as failure:
                if attempt == len(schedule):
                    raise
                logs[-1] += f"\n{failure}"
            else:
                break
    except subprocess.TimeoutExpired:
        error = f"Capture exceeded {timeout:g}s"
    except (OSError, ValueError, subprocess.CalledProcessError) as failure:
        error = str(failure)
    log = "\n\n".join(logs)
    (output / f"{name}.log").write_text(log + (f"\n{error}\n" if error else ""))
    return {"name": name, "elapsed_seconds": time.perf_counter() - started,
            "attempts": attempt, "error": error}


def shard_plan(plan, index, count):
    if not 1 <= index <= count <= len(plan):
        raise ValueError("Expected 1 <= shard <= count <= number of captures")
    # Interleave the catalogue so every runner gets both sizes and themes.
    return plan[index - 1::count]


def capture_all(plan, output, workers, timeout=60, *, build_seconds=None, shard=None):
    if not 1 <= workers <= 4:
        raise ValueError("workers must be between 1 and 4")
    names = [item[0] for item in plan]
    if len(names) != len(set(names)):
        raise ValueError("Capture names must be unique")
    output.mkdir(parents=True, exist_ok=True)
    if shard:
        plan = shard_plan(plan, *shard)
    manifest = output / (f"manifest-{shard[0]}.json" if shard else "manifest.json")
    manifest.unlink(missing_ok=True)
    started = time.perf_counter()
    with ThreadPoolExecutor(max_workers=workers) as pool:
        results = list(pool.map(lambda item: capture_one(item, output, timeout), plan))
    failed = [result["name"] for result in results if result["error"]]
    elapsed = time.perf_counter() - started
    retries = sum(max(0, result["attempts"] - 1) for result in results)
    manifest.write_text(json.dumps({
        "workers": workers,
        "build_seconds": build_seconds,
        "elapsed_seconds": elapsed,
        "retries": retries,
        "expected": len(plan),
        "completed": len(results) - len(failed),
        "captures": results,
    }, indent=2) + "\n")
    print(f"Captured {len(results) - len(failed)}/{len(results)} native states in {elapsed:.2f}s "
          f"with {workers} workers ({retries} retries) in {output}")
    if failed:
        raise RuntimeError(f"{len(failed)} captures failed (see individual logs): {', '.join(failed)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("output", nargs="?", type=Path, default=root / "apps/desktop/preview-results")
    parser.add_argument("--workers", type=int, choices=range(1, 5), default=min(4, os.cpu_count() or 1))
    parser.add_argument("--changed-since", metavar="REF",
                        help="capture smoke scenes and areas changed since the merge base with REF")
    parser.add_argument("--only", action="append", default=[], metavar="LABEL",
                        help="capture only this scene or interaction label (repeatable)")
    parser.add_argument("--binary", type=Path, help="use a prebuilt desktop executable")
    parser.add_argument("--shard", type=int, nargs=2, metavar=("INDEX", "COUNT"),
                        help="capture one interleaved shard (1-based)")
    args = parser.parse_args()
    if args.changed_since is not None:
        args.only.extend(changed_labels(args.changed_since))
    output = args.output.resolve()
    if args.binary:
        capture_all(capture_plan(args.binary.resolve(), output, args.only), output, args.workers,
                    shard=args.shard)
        return
    started = time.perf_counter()
    build = subprocess.run(
        ["cargo", "build", "--locked", "-p", "caelum-desktop", "--message-format=json-render-diagnostics"],
        cwd=root, text=True, stdout=subprocess.PIPE, check=True,
    )
    build_seconds = time.perf_counter() - started
    print(f"Built desktop in {build_seconds:.2f}s", flush=True)
    artifacts = (json.loads(line) for line in build.stdout.splitlines() if line.startswith("{"))
    binary = next(Path(item["executable"]) for item in artifacts
                  if item["reason"] == "compiler-artifact" and item.get("executable")
                  and item["target"]["name"] == "caelum-desktop")
    plan = capture_plan(binary, output, args.only)
    capture_all(plan, output, args.workers, build_seconds=build_seconds, shard=args.shard)


if __name__ == "__main__":
    main()
