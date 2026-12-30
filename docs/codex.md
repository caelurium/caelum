# Codex provider

## Setup

1. Install the [Codex CLI](https://developers.openai.com/codex/cli). In a terminal, run `codex --version` to check that your shell can find it.
2. Run `codex login` and follow the sign-in prompts. Run `codex login status` to confirm you’re signed in.
3. [Open a project](desktop.md#start-a-session) in Caelum and choose **Codex** in the composer. Caelum uses your Codex login; you don’t need to enter it again in Caelum.

If Codex is missing or unavailable, see [first-session troubleshooting](desktop.md#first-session-troubleshooting).

## Composer

Open the model picker to switch **Fast mode** on or off for supported models. Hover over the switch for Codex’s speed and usage details. **Save as default** includes that choice. Switching models uses the new model’s own default.

Type `$` in Home or a conversation to see enabled skills for the active checkout. Tab or Enter inserts a skill name. Caelum resolves its path on the machine running Codex, including for queued messages.

In an idle conversation, use `/compact` or **Compact session** in the context meter to start `thread/compact/start`. `/review` reviews uncommitted changes inline; `/review check the migration` passes custom instructions to `review/start`.

## Permissions

New threads default to **Ask** (`workspace-write`, `untrusted`). **Ask** and **Auto (workspace)** allow outbound network access on turns. **Auto-review with Guardian** uses `on-request` and routes requests to Codex’s `auto_review` reviewer, with network access disabled inside the workspace sandbox. **Full access** removes sandbox restrictions. When a thread resumes, Caelum restores the recognized permission preset unless you have a pending selection.

## Protocol behavior

Local projects share a detached `codex app-server` for the same Codex home. Each checkout has its own authenticated loopback WebSocket. Quitting or rebuilding Caelum disconnects those clients and leaves running turns on the server. Reopening a checkout resumes its active threads, including pending questions and approvals. Use **Cancel turn** to stop a turn. [VM sessions](remote-machines.md) forward the VM’s WebSocket app-server instead.

For [desktop session tools](api.md#mcp-in-local-sessions), Caelum checks the
checkout’s effective `config/read` result before `thread/start`, `thread/fork`
and `thread/resume`. It supplies only `mcp_servers.caelum` as a request
override and skips it if the name is already configured (even if disabled) or
the configuration cannot be read. Codex keeps the existing configuration of
already loaded threads. No `config.toml` changes are needed.

The implementation follows the current [Codex app-server documentation](https://developers.openai.com/codex/app-server) and [authentication documentation](https://developers.openai.com/codex/auth). JSON-RPC responses are correlated independently from notifications; output deltas and item lifecycle events are forwarded to the desktop. Command execution and file-change approval requests are shown inline in the requesting session. Cancelling a turn sends `turn/interrupt`. If the server itself exits, Caelum starts a new one on reconnect and can recover persisted history. After a CLI update, Caelum replaces the old server on an idle reconnect.

History uses `thread/turns/list` with `itemsView: "full"`, newest-first pages and opaque cursors. Native items cross the desktop boundary intact and share stable identities with live events.

`model/list` supplies models, reasoning efforts, service tiers and their defaults. `config/read` resolves the checkout’s default model and `service_tier`. Caelum sends the advertised Fast tier ID (for example, `priority`) or `default` for standard speed as `serviceTier` on `thread/start` and `turn/start`. The next turn applies pending model, effort and speed changes. `thread/resume` restores them on reconnect.

Reasoning summary sections stream by `summaryIndex`, with `contentIndex` tracking raw reasoning when available. The desktop prefers provider-supplied summaries, displays expandable thinking previews, and reconciles final items with in-flight history. The composer outline pulses throughout the turn, including long gaps without events. Running tools and commands show elapsed time, and reduced-motion preferences disable the pulse.

Sidebar details use the branch Caelum records at execution start/completion, falling back to native `thread.gitInfo.branch` from `thread/read` for unobserved sessions. This catches branches created during a turn and keeps historical sessions stable across checkout changes. Associations persist across restart and archive/undo. Session rows and PR discovery use `Command::BranchDetails` to refresh this metadata without requesting turn diffs.

`Command::Details` and the provider’s `session_details` method also sum added/deleted patch lines from completed `fileChange` items in the newest turn (`thread/turns/list`, `limit: 1`). Unavailable history leaves line counts absent. These counts cover provider-reported file edits, rather than the project’s entire working-tree diff.

Archiving uses `thread/archive`; Undo uses `thread/unarchive`. Both validate the thread’s canonical working directory, and active threads cannot be archived. Listings request `archived: false`. The desktop removes archived session caches and saved selection records, invalidates in-flight snapshots, and retains the latest archived draft/settings for Undo.

`/fork` sends `thread/fork` with the selected provider turn's inclusive
`lastTurnId`. The app checks the server version reported by `initialize` first:
older CLIs can ignore unknown parameters and copy more history than requested.

`/rename` uses `thread/name/set`. `/edit` requires Codex 0.145.0+ for the
exclusive `beforeTurnId` fork boundary. `/rewind` uses `thread/revert` on
paginated threads with Codex 0.148.0+; Caelum requests paginated history when
creating threads on these versions. Older threads or unsupported servers may
reject rewind; `/fork` remains available. Rewind verifies the checkout, idle
state and the previewed history tip before acting on a turn ID. It changes
conversation history only, never files. Export uses full `thread/turns/list`
pages and can include only the items Codex persisted.

The app-server command and protocol can change with Codex CLI releases. Live CLI/auth behavior should be checked with an installed Codex CLI in addition to the fake-server protocol and lifecycle tests.
