# Local control API

The desktop that holds the workspace lock listens on `127.0.0.1` while it is
running. Read `~/.caelum/workspace-v1.api.json` for the port and bearer token.
With `CAELUM_STATE` or `CAELUM_RUNE_STATE`, replace the state file's extension
with `api.json`. This owner-only file is replaced at startup and removed on exit.
The token grants access to all workspace sessions. Browser origins are rejected.

## MCP in local sessions

With the desktop API running and the [CLI installed](cli.md#install), Caelum
offers `caelum mcp` over stdio to local interactive sessions. It looks for an
executable beside the running binary first, then on `PATH` and in the usual
provider install directories. The adapter receives the absolute `CAELUM_STATE`
path and reads the current API token itself on each call.

* Antigravity receives `caelum` in `mcpServers` on ACP `session/new` and
  `session/load`. Caelum [automatically approves](security.md#provider-approvals)
  calls to this adapter's known tools in those sessions. Catalogue probes keep
  an empty list.
* [Codex](codex.md#protocol-behavior) uses a thread-local override.
* [OpenCode](opencode.md#cross-session-tools) registers the server at runtime
  for the checkout. Other clients using the same location share its tools.

These tools can read and prompt sessions across the desktop workspace.
Caelum skips automatic setup when the API or CLI is unavailable, and never
forwards the desktop server to SSH or VM providers.

## HTTP examples

```sh
record="$HOME/.caelum/workspace-v1.api.json"
api() {
  curl --noproxy '*' -sS -H "Authorization: Bearer $(jq -r .token "$record")" \
    "http://127.0.0.1:$(jq -r .port "$record")$1" "${@:2}"
}
api /openapi.json
api /api/worktrees
api /api/sessions
api /api/sessions --json '{"worktree":"/path/to/open/checkout","provider":"opencode","prompt":"Review the diff"}'
api "/api/sessions/$id/prompt" --json '{"prompt":"Summarize your findings"}'
api "/api/sessions/$id"
page=$(api "/api/sessions/$id/messages")
if next_cursor=$(jq -er .next_cursor <<<"$page"); then
  api "/api/sessions/$id/messages?cursor=$next_cursor"
fi
api /api/events -N
```

Use an available open checkout and `codex`, `opencode` or `antigravity`.
Creation returns 201 and a session object. Without a prompt, the provider starts
on the first submission. The UUID belongs to the Desktop session, including
before a provider thread exists, and survives workspace restore. The list
includes archived sessions; forgotten sessions are omitted.
Prompts are literal text, limited to 256 KiB including JSON. A 202 submission
means accepted, possibly queued. Check `status`, `queued` and `error` for progress.
On timeout, check history before resending: a prompt may already have been accepted.

The SSE stream sends an initial `change` and coalesced invalidations
for runtime events and API mutations. Refresh the relevant resource on change.

## Archiving sessions

`POST /api/sessions/{id}/archive` archives an idle session. Omit the body or
send `{}` or `{"archived":true}`. Send `{"archived":false}` to restore it.
The MCP equivalents are `sessions_archive({id})` and
`sessions_archive({id, archived: false})`.

The response is the updated session summary (200), including `status: "archived"`
after archiving. Repeating the same request is safe. Unknown or forgotten IDs
return 404. A busy session, pending input, queued work or a provider refusal
returns 409.

## Multiple projects in one session

Choose a primary project, then open **Add (+) → Add projects** in the composer
on Home, in a new draft or in an existing conversation. From Home,
this moves your prompt and attachments to an unsent session tab. Choose
**Add Nova…** for an open checkout or **Open another folder…** for a local
repository. Choose access or create a writable worktree with its own base
and branch. Click `caelum +2` to add more projects, change access or remove one.
Create worktrees one at a time; a failed creation leaves earlier worktrees in
place. Choose **Save as group…**, enter a name and click **Save group**.
Use the same name to replace a group. Search for its exact name to delete it.

Use the canonical paths returned by `worktrees_list`. The primary `worktree`
owns the conversation. All roots must be distinct, non-overlapping Git
checkouts on one machine. Caelum rechecks the physical roots before sending.
Search by any member or branch to find the conversation under its primary.

| Provider | Machines | Additional checkouts |
| --- | --- | --- |
| Codex | Local, saved SSH, native Boat | `read` or `write`; requires workspace sandboxing |
| OpenCode | Local, saved SSH, native Boat runner | `write` under provider permissions; requires the v2 session instructions endpoint |
| Antigravity | Local | `write` under provider permissions; receives an ACP context block each turn |

OpenCode and Antigravity receive the exact current paths without changing
their permission rules. They may ask for access or deny it. Removing a path
updates task context; it does not revoke existing provider permissions.
Both reject `read` instead of treating it as advisory.

```sh
api /api/groups --json '{
  "name":"Caelurium",
  "group":{"worktree":"/projects/caelum","projects":[
    {"worktree":"/projects/nova","access":"write"},
    {"worktree":"/projects/conflux","access":"read"}
  ]}
}'
api /api/sessions --json '{"worktree":"/projects/caelum","provider":"codex","group":"Caelurium"}'
api "/api/sessions/$id/projects" --json '{"projects":[]}'
api /api/groups/delete --json '{"name":"Caelurium"}'
```

The corresponding MCP tools are `groups_save`, `sessions_create`,
`sessions_projects` (include `id`) and `groups_delete`. `groups_list` reads
`GET /api/groups`. `sessions_status` includes the session's `projects` and
`project_status` with each additional checkout's last observed branch.
Passing `projects` at launch replaces the group's additional checkouts for
that session. Saving or deleting the group never updates existing sessions.
Membership changes require an idle session and apply to the next turn.

For Aegis, use `machines_list` and `worktrees_list` first. Pass `machine` at
the top level of `groups_save` and `sessions_create`, with physical paths on
that machine. A group saved locally also works if each project has an explicit
pairing on Aegis. A missing pairing fails rather than picking a similarly
named directory. To mix fresh and existing worktrees, call `worktrees_create`
for each fresh SSH checkout and use the returned paths as `projects`.
If creation fails, keep the successful paths and retry only the failed one.

```json
{
  "machine": "Aegis",
  "worktree": "/srv/caelum",
  "provider": "codex",
  "group": "Caelurium",
  "projects": [
    {"worktree": "/srv/nova-feature", "access": "write"},
    {"worktree": "/srv/conflux", "access": "read"}
  ]
}
```

On Boat, use the machine ID returned by `machines_list`. Only ready checkouts
already registered on the same VM and account can participate. The remote
routes support listing those roots, saving groups and launching with `group`,
`projects` and `prompt`. Worktree creation and SSH launch options such as
`expected_branch` are unavailable on Boat.

Codex receives a workspace-write sandbox with the primary checkout as cwd
and only `write` members as extra writable roots. It can read outside these
roots. Network access, implicit writable temporary directories and sandbox
escalation are disabled for these turns, including after clearing the list.
In Changes, use the terminal beside a writable checkout to commit, push or
run `gh pr create` from that repository outside the agent sandbox. Check the
branch in each repository header before publishing. Each terminal starts in
its own checkout; a failed push does not affect the other repositories.

## Session history

`GET /api/sessions/{id}/messages` and MCP `sessions_read` return `messages` in
chronological order, up to 50 at a time, newest page first. Start with just the
session ID. Pass the opaque `next_cursor` as `cursor` on the next request until
it is null. Prepend each older page to reconstruct the conversation.

The cursor points just before the oldest entry returned. New messages and
streaming updates do not move that boundary. For example, after reading 51–100,
the next page is 1–50 even if 101 arrives. Read the latest page again to see
new entries or updated content.

If older provider history needs loading, HTTP 202 (MCP `status: "loading"`)
echoes the requested cursor or offset. Retry with the same arguments.

A rewind, a provider switch or the removal of the boundary entry invalidates
the cursor. An invalid cursor or one from another session returns HTTP 409
(MCP tool error). Restart pagination without the cursor. After a desktop
restart, rediscover the session ID first; old IDs return 404.

Existing clients can still pass `next_offset` as `offset` until null. Offsets
count from the live tail, so changes can repeat or skip entries. Supplying both
`cursor` and `offset` is an error (HTTP 400).

## Saved SSH machines

`GET /api/machines` returns saved IDs, names and addresses. Use an ID when
names repeat. The following routes take JSON and only contact a saved endpoint,
using Desktop's OpenSSH configuration, agent and strict host-key checks.

| POST route | Required fields | Optional fields |
| --- | --- | --- |
| `/api/ssh/worktrees` | `machine` | `worktree` (inspect one absolute Git root) |
| `/api/ssh/worktrees/create` | `machine`, `worktree`, `base`, `branch` | |
| `/api/ssh/sessions` | `machine`, `worktree`, `provider` (`opencode` or `codex`) | `group`, `projects`, `model`, `effort` (alias `variant`), `expected_branch`, `title`, `prompt` |

Worktree rows contain `machine` (ID), `machine_name`, `path`, `branch` (null
for detached HEAD) and `available`. Session results use `worktree` for the
physical path and include the same machine identity, branch, model and effort.
The separate launch route prevents older desktops from treating SSH paths as
local paths. Subsequent reads and prompts use the normal UUID routes above.
See the [five-session MCP example](opencode.md#running-sessions-on-a-saved-ssh-machine).
