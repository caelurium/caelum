# OpenCode provider

Caelum integrates with the local OpenCode v2 server API and `/api/event` SSE stream. It attaches to a healthy registered background service so sessions running in other OpenCode clients update live. If no healthy service is available, it starts an owned `opencode serve` process per project, bound to `127.0.0.1` on an available local port.

On a [personal SSH machine](remote-machines.md#opencode-on-a-personal-machine), Caelum reuses or starts the SSH user’s shared OpenCode v2 service. Install OpenCode and sign in on that machine. Caelum connects over SSH and leaves the service running when you disconnect.

Session operations validate the current session ID and checkout from fresh
metadata. Activity is fetched separately for history, resume, session lists and
busy-state checks. Ownership-only operations such as prompts, cancellation,
session diffs, shell reads and inbox recovery skip the unused active-session map.
The application bundles resume metadata and the first history page in one worker
completion; there is no cross-request metadata or activity cache.

If OpenCode moves a session to another linked Git worktree, refreshing or restoring
it resolves its current directory and verifies that destination against Git's
worktree list, preserving repository-subdirectory scope. Caelum rebinds the
existing local session before reconnecting, retaining its draft, attachments,
history and reading position. In-flight local operations finish with their
original owner; old-checkout read results are discarded. Desktop-held queued
prompts remain paused after a move. If the session moved to a different project,
open its **exact destination directory** in Caelum and choose **Refresh sessions**
beside **Sessions**. Caelum verifies the session ID and current directory with
OpenCode, then shows the original conversation under the destination project,
even if the previous directory is gone. Moves between open projects also update
from OpenCode’s live move event. If the conversation was archived, look for it
in the destination’s OpenCode **`/sessions`** picker. Discovery requests the 100
most recent active and 100 most recent archived sessions for that exact directory.
A failed archive request keeps the local session available for refresh.

`/fork` uses OpenCode's native session fork. For an earlier turn, the boundary
is **before the following user message**, retaining the selected exchange. For
the newest turn, Caelum checks that the end of history still matches the picker.
The new session is opened only after checking the returned checkout, source and
message boundary. If history has changed, reload the picker before retrying.

`/edit` uses the selected user message itself as the exclusive boundary. It
restores Caelum context snapshots, inline images and provider-stored image blobs
into the child draft. `/rewind` previews the snapshot diff for the chosen range
and, after confirmation, stages that message with `files: false` for history
alone or `files: true` for the explicit file-restore action. It commits the
verified staged boundary. If a revert is already staged, or commit is
interrupted, inspect it in OpenCode and commit or clear it before retrying.
Export follows the message endpoint's opaque cursors to the oldest record.

Waiting activity uses `/api/shell`, filtering running commands by `metadata.sessionID` after validating session ownership. This works with OpenCode 2.2.1 and does not require the newer experimental job endpoint. The selected session and sessions with known running commands refresh on shell/tool/execution events and focus while the app is visible.

The persistent composer strip offers per-command output and Stop. The adapter checks
ownership with `GET /api/shell/{id}`, reads a tail of at most 12,000 bytes through
`GET /api/shell/{id}/output` and stops with `DELETE /api/shell/{id}`. Expanded output
refreshes every two seconds. Stop uses a control worker and retains cached output if
its final read fails. Completion/Stop removes live caches; late lists and reads cannot
restore a finished command. At most 64 output tails are cached per checkout.

Tool-launched background completions arrive as synthetic messages tagged
`source: shell`. Live events and restored history render these as expandable
command results with output, Copy, and exit status. An open output reader switches
to the final transcript output when the running command's cache is retired.

Subagent calls appear as task disclosures. Expand the task name to peek at the
child's latest exchange or pending question without leaving the parent. Its
prompt and result can be copied independently. Collapse the row, or press Escape
while its heading is focused, to return to reading.
Background launch acknowledgements remain running until the provider's tagged
completion report arrives. Live reports and restored history finish the original
task without duplicating its output; older reports cannot finish a newer follow-up.
The composer and sidebar indicate outstanding subagents while the parent waits.
While subagents are active, a docked strip above the composer shows live progress.
A single active subagent with no successful siblings appears as a flat row with its
task description and status, **Stop** while it runs, and **Inspect**; **Inspect**
opens the **Subagents** drawer. Two or more active tasks, or successful tasks
alongside active ones, keep the summary row with expand/collapse, **Inspect all**,
and **Stop all** while any task is running.
The drawer lets you filter by status, search by task/agent/model, peek at child
output, stop a running subagent, or jump straight to a child needing input. **Open
session** resumes the child in its captured checkout, preserving the parent draft;
the child offers **Back to parent session**. Child history is loaded on demand
through the normal scoped resume path.

![A child conversation expanded beneath its parent prompt](design/previews/rune-dark-subagent-peek-small.png)

## Setup

1. Install OpenCode and make `opencode` available on `PATH`. Finder launches also discover common Homebrew, Nix, user-local and Node-manager installations, including their runtime PATH.
2. Configure and sign in to at least one provider in OpenCode. Caelum relies on OpenCode's existing provider configuration and credentials and does not copy or store them.
3. Open a project in Caelum and select **OpenCode** in the new-session composer. Caelum connects when sessions are loaded or created.

Service discovery reads `${XDG_STATE_HOME:-~/.local/state}/opencode/service.json`, verifies the loopback endpoint's readiness, PID, and version through `/api/info`, and uses the registered Basic authentication password when present. The shared service remains running when Caelum closes. An explicitly configured executable uses an owned server instead.

OpenCode's managed v2 server always uses Basic authentication: when `OPENCODE_SERVER_PASSWORD` is unset, the CLI generates a random password and prints it during startup. Caelum captures that startup password privately and authenticates using OpenCode's default `opencode` username. If `OPENCODE_SERVER_PASSWORD` is set for Caelum, the managed server inherits and reuses it instead. You do not need to configure a password manually. Authentication failures and HTTP/API errors appear in the relevant session or provider surface.

## Protocol behavior

Type `$` in the Home or session composer to choose an OpenCode skill for the active checkout. Tab or Enter completes the skill ID. You can also type the exact ID yourself, for example `$review check this diff`. Caelum sends matching IDs as native skill attachments and keeps the text as written, including in queued prompts.

- Sending while a turn is running queues the prompt with `delivery: "queue"`. The queue panel reconciles inbox snapshots and enqueue/deliver/cancel events by message ID, restores native pending inputs on reconnect, and supports cancellation and idempotent retry. Messages with pending model/effort/agent overrides are held in the desktop until the current turn completes, so the running turn keeps its settings; subsequent messages retain their order behind those inputs. Desktop-held queues (including Codex) survive navigation while Caelum is open. Stop and failed sends pause desktop-held inputs until Resume queue.

- Chat displays image attachments, Markdown images, and image tool results with expandable previews. Project images use scoped, bounded native reads; `media:` references use the authenticated provider connection. Internal system messages and reminder envelopes are filtered at the presentation boundary, including copy and recall.

- The adapter verifies the local server by listing sessions through `GET /api/session` and scopes all session operations to the canonical project directory.
- Sessions are created, restored, and listed through the v2 `/api/session` endpoints. Prompts use `/api/session/{sessionID}/prompt`; cancellation uses `/interrupt`.
- Every three successful executions observed for an automatically named session, Caelum requests a fresh title with `PATCH /api/session/{sessionID}` and `{"title":""}`. OpenCode chooses the title model and publishes `session.renamed`; generation does not add conversation messages. `/rename` sends an explicit title and disables this cadence for the session across restarts. For automatic titles, overlapping requests coalesce and retries wait for another three successful executions. Failed or interrupted executions do not count.
- The sidebar Refresh button and session-menu Refresh actions reload session history and provider metadata. Title generation follows the successful-execution cadence above.
- Archiving uses `PATCH /api/session/{sessionID}` with `archived: true`; Undo sends `false`. Active sessions cannot be archived, and listings request `archived=false`. The desktop removes the scoped saved session/selection, invalidates pending snapshots, and retains the latest archived draft/settings for Undo.
- Sidebar rows and PR discovery load optional details without blocking navigation. `/api/session/{sessionID}/diff?context=0` supplies added/deleted line counts for the newest user-message turn. Caelum records the local branch on `session.execution.started` and succeeded/failed/interrupted completion events, persisting associations across restart and archive/undo. Directory-wide `/api/vcs` metadata is not used to attribute branches to historical sessions; older sessions gain an association the next time they execute while connected. Concurrent sessions in one checkout suppress ambiguous updates. Missing diff metadata leaves counts absent; completed turns and refreshes update them.
- `/api/event` streams native server events. Caelum waits for the first stream frame before loading snapshots or sending prompts. Text, reasoning, and tool lifecycle events retain stable identities and their original order; text and reasoning ordinals are scoped by message and fragment kind. Thinking appears in expandable Markdown with a compact preview.
- History pages retain native message content, tool input/output, errors, timing, and current session activity. The initial message page uses `order=desc`; subsequent pages use only the opaque cursor and limit. The desktop refreshes the selected session on focus, selection, and periodically to recover missed events, reconciling snapshots with any newer live updates.
- The composer outline pulses throughout thinking, responses, tool calls, and retries, with a static cue for required approvals. Running tools show elapsed time. A completed model step does not end the session's working state, and reduced-motion preferences disable the pulse.
- Available models, model-specific effort variants, primary agents and subagent profiles come from `/api/model` and `/api/agent`; `/api/model/default` resolves the default model. In **Settings → Providers → OpenCode**, **Subagent models** routes OpenCode subagents (such as `explore` and `general`) to a separate model by updating `agents.<id>.model` in the active OpenCode global config file and calling `/api/location/reload` (including over SFTP on Boat OpenCode VMs). New-session model, effort and agent selections are passed together to session creation, avoiding an unnecessary effort-switch history item before the first prompt. Pending model and effort selections in existing sessions are applied through `/api/session/{sessionID}/model` before the next prompt, with effort encoded as `model.variant`. Default effort omits the variant; switching models resets it. Failed submissions retain selections and the draft for retry. Model-selection events and history refreshes keep the configured model and effort current across clients. Prompts carry a client message ID so optimistic messages reconcile with persisted history.
- Execution failures appear as session-owned, dismissible notices with readable messages and **Copy details** for the original provider error. New submissions, provider retries and resumed responses clear the notice; stale events and history reads cannot restore a superseded failure. A failure pauses queued work until explicit resume. ChatGPT token-sharing connections can reject effort-switch history with `subscription_sharing_unsupported_capability`; affected sessions may require a fresh session with the desired model and effort selected before its first prompt, or an API-key connection configured in OpenCode.
- `permission.asked` events are shown inline in the requesting session. **Allow once** maps to OpenCode's `once` decision; denial maps to `reject`. Caelum never sends the `always` decision.
- Owned server processes are registered for application shutdown and restarted on the next provider request after an SSE disconnect. Reconnecting to a shared service rediscovers its current registration.

The integration follows the API exposed by the installed OpenCode binary, so API changes may require an adapter update. The running server's `/openapi.json` is the authoritative schema for that installation.
