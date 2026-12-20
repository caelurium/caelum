# Local control API

The desktop that holds the workspace lock listens on `127.0.0.1` while it is
running. Read `~/.caelum/workspace-v1.api.json` for the port and bearer token.
With `CAELUM_STATE` or `CAELUM_RUNE_STATE`, replace the state file's extension
with `api.json`. This owner-only file is replaced at startup and removed on exit.
The token grants access to all workspace sessions. Browser origins are rejected.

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
api "/api/sessions/$id/messages?offset=0"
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

History returns up to 50 entries in chronological order, starting with the latest
page. Pass `next_offset` as `offset` for older entries until null. Offsets count
from the live tail. A 202 history response means retry the same offset after
loading. The SSE stream sends an initial `change` and coalesced invalidations
for runtime events and API mutations. Refresh the relevant resource on change.

## Saved SSH machines

`GET /api/machines` returns saved IDs, names and addresses. Use an ID when
names repeat. The following routes take JSON and only contact a saved endpoint,
using Desktop's OpenSSH configuration, agent and strict host-key checks.

| POST route | Required fields | Optional fields |
| --- | --- | --- |
| `/api/ssh/worktrees` | `machine` | `worktree` (inspect one absolute Git root) |
| `/api/ssh/worktrees/create` | `machine`, `worktree`, `base`, `branch` | |
| `/api/ssh/sessions` | `machine`, `worktree`, `provider` (`opencode` or `codex`) | `model`, `effort` (alias `variant`), `expected_branch`, `title`, `prompt` |

Worktree rows contain `machine` (ID), `machine_name`, `path`, `branch` (null
for detached HEAD) and `available`. Session results use `worktree` for the
physical path and include the same machine identity, branch, model and effort.
The separate launch route prevents older desktops from treating SSH paths as
local paths. Subsequent reads and prompts use the normal UUID routes above.
See the [five-session MCP example](opencode.md#running-sessions-on-a-saved-ssh-machine).
