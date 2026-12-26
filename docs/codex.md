# Codex provider

## Setup

1. Install the [Codex CLI](https://developers.openai.com/codex/cli). In a terminal, run `codex --version` to check that your shell can find it.
2. Run `codex login` and follow the sign-in prompts. Run `codex login status` to confirm you’re signed in.
3. [Open a project](desktop.md#start-a-session) in Caelum and choose **Codex** in the composer. Caelum uses your Codex login; you don’t need to enter it again in Caelum.

If Codex is missing or unavailable, see [first-session troubleshooting](desktop.md#first-session-troubleshooting).

## Permissions

New threads request the `workspace-write` sandbox and `untrusted` approval policy. Workspace permission modes (`Ask` and `Auto (workspace)`) keep filesystem writes scoped to the workspace while allowing outbound network (`networkAccess: true`) on turns.

## Protocol behavior

Local projects share a detached `codex app-server` for the same Codex home. Each checkout has its own authenticated loopback WebSocket. Quitting or rebuilding Caelum disconnects those clients and leaves running turns on the server. Reopening a checkout resumes its active threads, including pending questions and approvals. Use **Cancel turn** to stop a turn. [VM sessions](remote-machines.md) forward the VM’s WebSocket app-server instead.

The implementation follows the current [Codex app-server documentation](https://developers.openai.com/codex/app-server) and [authentication documentation](https://developers.openai.com/codex/auth). JSON-RPC responses are correlated independently from notifications; output deltas and item lifecycle events are forwarded to the desktop. Command execution and file-change approval requests are shown inline in the requesting session. Cancelling a turn sends `turn/interrupt`. If the server itself exits, Caelum starts a new one on reconnect and can recover persisted history. After a CLI update, Caelum replaces the old server on an idle reconnect.

History uses `thread/turns/list` with `itemsView: "full"`, newest-first pages and opaque cursors. Native items cross the desktop boundary intact and share stable identities with live events. Model choices, supported reasoning efforts, and model-default effort come from `model/list`; `config/read` resolves the project’s default model. New sessions pass the model choice to `thread/start`. Pending model and effort selections go to the next `turn/start`, which makes them defaults for subsequent turns. The pickers restore `model` and `reasoningEffort` from `thread/start` and `thread/resume` responses. Selections survive failed sends and reconnects.

Reasoning summary sections stream by `summaryIndex`, with `contentIndex` tracking raw reasoning when available. The desktop prefers provider-supplied summaries, displays expandable thinking previews, and reconciles final items with in-flight history. The composer outline pulses throughout the turn, including long gaps without events. Running tools and commands show elapsed time, and reduced-motion preferences disable the pulse.

Sidebar details use the branch Caelum records at execution start/completion, falling back to native `thread.gitInfo.branch` from `thread/read` for unobserved sessions. This catches branches created during a turn and keeps historical sessions stable across checkout changes. Associations persist across restart and archive/undo. Added/deleted counts sum patch lines from completed `fileChange` items in the newest turn (`thread/turns/list`, `limit: 1`). Details load for session rows and PR discovery and refresh after turns; unavailable history leaves line counts absent. These counts cover provider-reported file edits, rather than the project’s entire working-tree diff.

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
