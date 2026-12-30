# Roadmap

## Available in 0.1.299

- [Native desktop](../README.md) for Apple Silicon Macs and [Linux](linux.md)
  (x86-64 and ARM64), plus a standalone [CLI](cli.md).
- [Sessions](desktop.md#projects-and-sessions) with Codex, OpenCode and
  Antigravity, grouped project tabs, splits, history, bookmarks and provider switching.
- [Drafts and queues](desktop.md#drafts-queues-and-requests), approvals,
  questions, cancellation, image attachments, prompt templates and usage statistics.
- [Files, local diffs, terminal and worktrees](desktop.md#files-changes-terminal-and-worktrees),
  checkout commands and [GitHub review, checks and merging](pull-requests.md).
- [Remote machines](remote-machines.md): Codex and OpenCode over SSH or on Boat,
  plus Boat-managed Pi conversations. Reconnect to an interrupted checkout
  and inspect history before retrying an unconfirmed prompt.

## Quality work

- [Provider recovery and concurrency](https://github.com/caelurium/caelum/issues/690)
  and [keyboard and screen-reader acceptance](https://github.com/caelurium/caelum/issues/692):
  see the [acceptance matrix](design/desktop-acceptance.md) for coverage and open checks.
- [Long conversations](https://github.com/caelurium/caelum/issues/693):
  track input delay, frame pacing and memory using [repeatable workloads](performance/README.md).
- macOS distribution: releases are ad-hoc signed. Developer ID signing and
  notarization remain open.

## In review at 0.1.299

Follow the pull requests for [voice notes](https://github.com/caelurium/caelum/pull/684),
[project handoffs](https://github.com/caelurium/caelum/pull/694) and
[automations](https://github.com/caelurium/caelum/pull/695) for current status.

## Proposals

- Find and resume work: [conversation search](https://github.com/caelurium/caelum/issues/194),
  [summaries](https://github.com/caelurium/caelum/issues/685) and
  [saved layouts](https://github.com/caelurium/caelum/issues/687).
- Review and verify: [local diff comments](https://github.com/caelurium/caelum/issues/383),
  [verification loops](https://github.com/caelurium/caelum/issues/384) and
  [run comparisons](https://github.com/caelurium/caelum/issues/614).
