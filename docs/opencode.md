# OpenCode provider

## Setup

1. Install the [OpenCode v2 CLI](https://opencode.ai/docs/#cli). Run `opencode --version` in a terminal and check that the version starts with `2.`.
2. Run `opencode`. In its terminal interface, enter `/connect`, choose a model provider and follow the prompts. If you already have a working connection, reuse it.
3. Send a short message in OpenCode to check that the model responds.
4. [Open a project](desktop.md#start-a-session) in Caelum and choose **OpenCode** in the composer. Caelum connects automatically; you don’t need to run `opencode serve` yourself.

If OpenCode works in a terminal but not in Caelum, see [first-session troubleshooting](desktop.md#first-session-troubleshooting).

A [Boat runner](remote-machines.md#prepare-an-opencode-runner) needs its own **Sign in on VM…** step. For [personal SSH machines](remote-machines.md#opencode-on-a-personal-machine), install OpenCode and sign in on the host.

## Connections and sessions

All local projects and worktrees share one OpenCode v2 background service. Caelum connects to the registered service or starts it with `opencode serve --service --hostname 127.0.0.1`. Each checkout has its own `/api/event` stream. The service keeps running when Caelum closes, so the next launch can reconnect to ongoing work.

On a personal SSH machine, Caelum reuses or starts the SSH user’s shared OpenCode v2 service and leaves it running when you disconnect.

Session operations validate the current session ID and checkout from fresh
metadata. Activity is fetched separately for history, resume, session lists and
busy-state checks. Ownership-only operations such as prompts, cancellation,
session diffs, shell reads and inbox recovery skip the unused active-session map.
The application bundles resume metadata and the first history page in one worker
completion; there is no cross-request metadata or activity cache.

### Attach to an external turn

Choose **OpenCode** in the same local or personal SSH checkout as the original
client. Open **`/sessions`** and select a running session. Running sessions sort
first. Hover a title for the checkout and full ID. To attach directly, including
outside the recent list, paste the exact `ses_…` ID or `opencode://session/ses_…`
into the search field and press Enter. The link supplies only an ID; it cannot
choose a host, credentials or directory.

Caelum checks the running service and current checkout before opening the stream
and history together. Attach requires a live registration, reuses an existing
local tab and leaves unsent work alone.

* **Live · Interactive** supports prompts, queued follow-ups, answers,
  one-shot approvals and **Cancel turn**. Cancelling affects the original
  client too. Decisions made there dismiss the corresponding requests here.
* **Live · View only** follows output when the service cannot synchronise
  pending questions or permissions. Refresh to check again.
* **Detach** stops following the turn here, leaving the service and turn
  running. The loaded transcript becomes **History only**. **Reattach** checks
  the service, ID and checkout again. A disconnect also requires a fresh check;
  a saved external link opens detached after restarting Caelum.

Other providers have history discovery, not external attachment. Local
[Codex](codex.md) can rejoin live turns on Caelum’s own detached
app-server, including notifications, approvals and interrupts.
Antigravity uses ACP `session/list` and `session/load` to replay
history. Neither adapter can verify and take over another client’s live
request channel. Their normal resumed conversations still support new turns.

### Antigravity recovery

With `agy` 1.6.4, Caelum runs `agy acp --stdio --process-per-session` from
an empty directory and supplies each checkout as the session's `cwd`.
`agy server` and `/detach` serve interactive CLI sessions. ACP advertises
`session/load` and `session/resume`, but neither transfers a running stdio
prompt, permission requests or its event stream to another client. Loading
an active session can interrupt the prompt.

On exit, Caelum closes ACP stdin and gives `agy` up to two seconds to flush
history and stop its workers before terminating the process. On connection
loss, pending requests are dismissed and unfinished work is marked interrupted.
Reopening the conversation starts a fresh connection and replays saved updates
with `session/load`. Check the last messages and local changes before continuing.
Caelum never automatically resends the interrupted prompt.

### Moved sessions

If OpenCode moves a session to another linked Git worktree, refreshing or restoring
it resolves its current directory and verifies that destination against Git's
worktree list, preserving repository-subdirectory scope. Caelum rebinds the
existing local session before reconnecting, retaining its draft, attachments,
history and reading position. In-flight local operations finish with their
original owner; old-checkout read results are discarded. Desktop-held queued
prompts remain paused after a move. If the session moved to a different project,
open its **exact destination directory** in Caelum and choose **Refresh sessions**
above the sidebar session list. Caelum verifies the session ID and current directory with
OpenCode, then shows the original conversation under the destination project,
even if the previous directory is gone. Moves between open projects also update
from OpenCode’s live move event. If the conversation was archived, look for it
in the destination’s OpenCode **`/sessions`** picker. Discovery requests the 100
most recent active and 100 most recent archived sessions for that exact directory.
A failed archive request keeps the local session available for refresh.

On a Boat VM or personal SSH machine, Caelum follows moves to linked Git
worktrees on that machine. If you were disconnected during the move, reopen
the original conversation or refresh it. Caelum checks the location with
OpenCode and Git on the host, then reconnects the same tab. Other sessions
stay in their original checkouts. For a different repository on a personal
SSH machine, open the destination checkout on that machine with **OpenCode**
and refresh sessions there.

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

Waiting activity uses `/api/shell`, filtering running commands by
`metadata.sessionID` after validating session ownership. This works with
OpenCode 2.2.1 without the experimental job endpoint. While the window is
active, Caelum checks sessions with running commands every ten seconds to
catch missed completions, even when their logs are collapsed.

Expand a background command above the draft to read its log in place. The adapter checks
ownership with `GET /api/shell/{id}`, reads a tail of at most 12,000 bytes through
`GET /api/shell/{id}/output` and stops with `DELETE /api/shell/{id}`. Only the open
log in the active composer refreshes every two seconds. Stop uses a control worker
and retains cached output if its final read fails. Completion/Stop removes live
caches; late lists and reads cannot restore a finished command. At most 64 output
tails are cached per checkout.

Tool-launched background completions arrive as synthetic messages tagged
`source: shell`. Live events and restored history render these as expandable
command results with output, Copy, and exit status. If a command disappears
from the running list or OpenCode returns a matching shell-not-found error,
Caelum stops polling it, keeps the last output and checks the latest page of
session history once. The log shows **Exit unknown** until a result confirms
the outcome. Final output replaces the cached text when available.

Subagent calls appear as task disclosures. Expand the task name to peek at the
child's latest exchange or pending question without leaving the parent. Its
prompt and result can be copied independently. Collapse the row, or press Escape
while its heading is focused, to return to reading.
Caelum stops the timer when OpenCode reports that the child finished, even if
the result is still in the parent's inbox. After a reconnect, opening the child
can recover a missed completion from its history. Follow-ups that share a child
show the result once, and an older result cannot stop a newer run.

Click a task name above the draft to visit its conversation in the parent’s tab.
A single running task has **Stop** and **Inspect** actions. For a group, expand
the [counts above the draft](design/previews/rune-light-thread-subagents-expanded-small.png)
to see every active task. Questions and approvals come first. Scroll the list
independently of the queue and draft. **Stop all** and **Inspect all** stay in
the heading. With focus in the list, press Escape to collapse it.

In the drawer, filter by status, search by task, agent or model, and preview
child output. Choose **Respond** for a question or approval, or **Open thread**
to load the child’s history from the original checkout. Use **Back** to return
to the parent and its draft. Restarting Caelum restores the parent tab, even if
you were viewing a nested subagent.

![A child conversation expanded beneath its parent prompt](design/previews/rune-dark-subagent-peek-small.png)

## Server authentication

Caelum reads `${XDG_STATE_HOME:-~/.local/state}/opencode/service.json`, verifies the loopback endpoint's readiness, PID, and version through `/api/info`, and uses the registered Basic authentication password when present. OpenCode manages the private registration and replaces stale records when the service starts.

Run `opencode service status` to inspect the service. Authentication failures and HTTP/API errors appear in the relevant session or provider surface.

## Code Mode

### Cross-session tools

With the desktop API running and the CLI installed, Caelum automatically
offers [session tools](api.md#mcp-in-local-sessions) when creating or forking a
local session and when sending work to an existing one. OpenCode v2 shares
runtime MCP servers across clients in the same checkout. Caelum checks
`/api/mcp` before adding `caelum` through `/api/experimental/mcp/caelum`,
respects existing entries (including disabled ones) and leaves config files
alone.

For persistent global access, or if your service lacks runtime registration,
run this once:

```sh
caelum mcp --register-opencode
```

This registers the current CLI executable as a global local MCP server named
`caelum`. Other OpenCode clients using this configuration share access to all
Caelum workspace sessions. Run the command again if the CLI moves. OpenCode
starts `caelum mcp` over stdio; only tool calls require the desktop to be open.
The adapter discovers the [local API](api.md) on each call.

```js
return await tools.caelum.sessions_list({})
```

Use `sessions_status`, `sessions_read` or `sessions_send` with an `id` from
the list. `sessions_send` also takes `prompt`. Use `worktrees_list` to find an
available checkout for `sessions_create` (`worktree`, `provider`, optional
`prompt`). A submitted prompt may be queued. Inspect status before resending.
When the session is idle, use `sessions_archive({id})` to archive it or
`sessions_archive({id, archived: false})` to restore it.

### Running sessions on a saved SSH machine

Save and verify the machine in **Settings → Remote machines** first. The MCP
client uses Desktop's SSH trust and provider connections. `machines_list`
returns the saved ID, display name and address. Pass the ID to distinguish
machines with the same name or the same checkout paths.

`worktrees_list({machine})` checks saved roots, repositories directly under
`~/.caelum/checkouts` on that machine and Git's linked worktrees, including
ones never opened in Desktop. Use `worktrees_list({machine, worktree})` to
inspect another absolute Git root. Use the returned canonical `path`, not
`~` or a local path. `sessions_create` can open an existing absolute root
directly. It checks the current branch and the remote provider's model and
reasoning choices before submitting. `title` names the Desktop conversation.
Only `worktrees_create` creates a new branch and linked directory, using the
same base resolution and storage location as Desktop's worktree picker.

For example, from one Code Mode client, start three independent workers, then
add two feature workers. Substitute your actual branch names and tasks, and
check `sessions_list` for existing work before running a launch again.

```js
const c = tools.caelum
const hosts = (await c.machines_list({})).filter(h => h.name === "Aegis")
if (hosts.length !== 1) throw Error("Select a saved machine by ID")
const machine = hosts[0].id
const trees = await c.worktrees_list({machine})
const bugs = [728, 729, 734].map(n => {
  const tree = trees.find(t => t.available &&
    t.path.endsWith(`/.caelum/checkouts/caelum-bug-${n}`))
  if (!tree || tree.branch !== `bug-${n}`) throw Error(`Check worktree for ${n}`)
  return tree
})
const launch = tree => c.sessions_create({
  machine, worktree: tree.path, expected_branch: tree.branch,
  provider: "opencode", model: "openai/gpt-6.3-astra", effort: "high",
  title: tree.branch, prompt: `Review the task for ${tree.branch} and propose a plan.`
})
const existing = await Promise.allSettled(bugs.map(launch))
const features = await Promise.allSettled(["feature-1", "feature-2"].map(async branch => {
  const tree = await c.worktrees_create({machine, worktree: bugs[0].path, base: "main", branch})
  return launch(tree)
}))
return {existing, features}
```

Inspect each result independently. In Desktop's **All projects** sidebar,
search for Aegis and open the five titles to see their branches, live tools,
transcripts and any approval or question prompts. Use the returned UUIDs
for monitoring. For example, in a subsequent call:

```js
const c = tools.caelum
const machine = "saved-machine-id"
const ids = ["bug-728-id", "bug-729-id", "bug-734-id", "feature-1-id", "feature-2-id"]
const rows = (await c.sessions_list({})).filter(s => s.machine === machine && ids.includes(s.id))
if (rows.length !== 5) throw Error("Check the five session IDs")
const followUps = await Promise.allSettled(rows.filter(s => ids.slice(3).includes(s.id))
  .map(({id}) => c.sessions_send({id, prompt: "Add regression coverage to your plan."})))
const monitor = await Promise.allSettled(ids.map(async id => ({
  status: await c.sessions_status({id}), history: await c.sessions_read({id})
})))
return {followUps, monitor}
```

Only the two feature sessions receive follow-ups. Busy sessions queue them.
Repeat just the monitoring calls to see `queued`, `needs_input` or a session's
own `error`. After a disconnect, reconnect the checkout in Desktop and read the
same UUID. If delivery was uncertain, check history and paused work before
retrying. Creating another session always starts a separate conversation.

### Agent permissions

OpenCode exposes [Code Mode](https://opencode.ai/docs/tools/#execute) through
`execute`. Caelum's Orchestrator preset inherits that permission while denying
shell commands, edits and recursive delegation. Loading the agent picker
respects existing agent definitions.

Older presets added `{"action":"execute","resource":"*","effect":"deny"}` to
`agents.orchestrator.permissions` in the global `opencode.json(c)`. To restore
Code Mode for that agent, remove just that rule. The setting is shared with
other OpenCode clients.

On OpenCode 2.5.1, the `agent()` and `llm()` JavaScript helpers require a
separate opt-in: set `codemode_agents` to `true` in the existing `experimental`
object. Use `/reload` in OpenCode to reload the plugin.

## Protocol behavior

Type `$` in the Home or session composer to choose an OpenCode skill for the active checkout. Tab or Enter completes the skill ID. You can also type the exact ID yourself, for example `$review check this diff`. Caelum sends matching IDs as native skill attachments and keeps the text as written, including in queued prompts.

- Sending while a turn is running queues the prompt with `delivery: "queue"`. The queue panel reconciles inbox snapshots and enqueue/deliver/cancel events by message ID, restores native pending inputs on reconnect, and supports cancellation and idempotent retry. Messages with pending model/effort/agent overrides are held in the desktop until the current turn completes, so the running turn keeps its settings; subsequent messages retain their order behind those inputs. Desktop-held queues (including Codex) survive navigation while Caelum is open. Stop and failed sends pause desktop-held inputs until Resume queue.

- Chat displays image attachments, Markdown images, and image tool results with expandable previews. Project images use scoped, bounded native reads; `media:` references use the authenticated provider connection. Internal system messages and reminder envelopes are filtered at the presentation boundary, including copy and recall.

- The adapter scopes session operations to the canonical project directory.
- Sessions are created, restored, and listed through the v2 `/api/session` endpoints. Prompts use `/api/session/{sessionID}/prompt`; cancellation uses `/interrupt`.
- With **Provider titles** (the default), Caelum requests a fresh title every three successful executions with `PATCH /api/session/{sessionID}` and `{"title":""}`. After 12 hours of inactivity, the first successful prompt refreshes the title and restarts the three-turn cadence. OpenCode chooses the title model and publishes `session.renamed`. Failed or interrupted executions do not count.
- Choosing a **Session titles and progress** model in **Settings → Providers** replaces that cadence with [background updates](desktop.md). Caelum uses `POST /api/experimental/generate/text` with the selected model and bounded message excerpts, then patches the session only when the title changes. Neither mode adds conversation messages. `/rename` protects the title across restarts.
- The sidebar Refresh button and session-menu Refresh actions reload session history and provider metadata. Title generation follows the successful-execution cadence above.
- Archiving uses `PATCH /api/session/{sessionID}` with `archived: true`; Undo sends `false`. Active sessions cannot be archived, and listings request `archived=false`. The desktop removes the scoped saved session/selection, invalidates pending snapshots, and retains the latest archived draft/settings for Undo.
- Sidebar rows and PR discovery use `Command::BranchDetails` to load branch metadata without blocking navigation or requesting `/diff`. `Command::Details` and the provider’s `session_details` method also fetch `/api/session/{sessionID}/diff?context=0` for added/deleted line counts for the newest user-message turn; missing diff metadata leaves counts absent. Caelum records the local branch on `session.execution.started` and succeeded/failed/interrupted completion events, persisting associations across restart and archive/undo. Directory-wide `/api/vcs` metadata is not used to attribute branches to historical sessions; older sessions gain an association the next time they execute while connected. Concurrent sessions in one checkout suppress ambiguous updates. Completed turns and refreshes update branch details.
- `/api/event` streams native server events. Caelum waits for the first stream frame before loading snapshots or sending prompts. Text, reasoning, and tool lifecycle events retain stable identities and their original order; text and reasoning ordinals are scoped by message and fragment kind. Thinking appears in expandable Markdown with a compact preview.
- History pages retain native message content, tool input/output, errors, timing, and current session activity. The initial message page uses `order=desc`; subsequent pages use only the opaque cursor and limit. The desktop refreshes the selected session on focus, selection, and periodically to recover missed events, reconciling snapshots with any newer live updates.
- The composer outline pulses throughout thinking, responses, tool calls, and retries, with a static cue for required approvals. Running tools show elapsed time. A completed model step does not end the session's working state, and reduced-motion preferences disable the pulse.
- Available models, model-specific effort variants, primary agents and subagent profiles come from `/api/model` and `/api/agent`; `/api/model/default` resolves the default model. In **Settings → Providers → OpenCode → Subagents**, you can choose a separate model and effort for each subagent, such as `explore` or `general`. Caelum updates `agents.<id>.model` in the active OpenCode global config file and calls `/api/location/reload` (including over SFTP on Boat OpenCode VMs). New-session model, effort and agent selections are passed together to session creation, avoiding an unnecessary effort-switch history item before the first prompt. Pending model and effort selections in existing sessions are applied through `/api/session/{sessionID}/model` before the next prompt, with effort encoded as `model.variant`. Default effort omits the variant; switching models resets it. Failed submissions retain selections and the draft for retry. Model-selection events and history refreshes keep the configured model and effort current across clients. Prompts carry a client message ID so optimistic messages reconcile with persisted history.
- Execution failures appear as session-owned, dismissible notices with readable messages and **Copy details** for the original provider error. New submissions, provider retries and resumed responses clear the notice; stale events and history reads cannot restore a superseded failure. A failure pauses queued work until explicit resume. ChatGPT token-sharing connections can reject effort-switch history with `subscription_sharing_unsupported_capability`; affected sessions may require a fresh session with the desired model and effort selected before its first prompt, or an API-key connection configured in OpenCode.
- `permission.asked` events are shown inline in the requesting session. **Allow once** maps to OpenCode's `once` decision; denial maps to `reject`. Caelum never sends the `always` decision.
- After an SSE disconnect, the next provider request checks the current registration and reconnects.

The integration follows the API exposed by the installed OpenCode binary, so API changes may require an adapter update. The running server's `/openapi.json` is the authoritative schema for that installation.
