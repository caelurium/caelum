# Desktop guide

## Projects and sessions

Open a project with **⌘O**, the **+** beside **Projects**, or
`caelum /path/to/project`. The sidebar keeps separate, independently scrollable
**Projects** and **Sessions** sections. Compact project rows hold project and
worktree navigation, creation and management. Right-click a project (or focus it
and press **⇧F10**) and choose **Move project up** or **Move project down**.
The order is saved across restarts, with each worktree under its own project.
Use a project's **×** or
right-click → **Close project** to close its checkout group. Sessions, drafts,
attachments, queues and running work are retained; reopening the folder returns to
the remembered session. Closing the final project returns to the welcome screen.
Clicking a project restores its remembered conversation across its worktrees.
If that session is unavailable or blank, existing conversations and unsent drafts
take precedence over creating a new session.
Arrow keys navigate each list; Tab enters a project's actions and Left/Right
moves between Create worktree and Close.
Project and session rows share initial badges. Colours are assigned from a varied
palette, avoiding colours already used by open projects and keeping each project's
colour stable while it stays open.

The session feed shows all open projects by default, with project identity, session
title, branch/worktree, provider, status and relative activity time. Change
**Settings → Appearance → Sidebar → Session scope** to **Current project** to
follow the selected project and its worktrees. This preference survives restarts.
The project filter above the feed temporarily narrows its scope. **⌘K** focuses
search, which matches titles, projects, providers, branches and worktrees within
that scope; Escape clears it. Closed projects and archived sessions stay out of
the active feed. Sessions with running or queued work, pending questions or
approvals appear above idle sessions. Within each group, the most recently
active session appears first. Recent activity is saved, and streaming tokens or
selecting a session do not change its recency. Pull requests below the feed
follow the same project scope, including **All projects**, and refresh when the
project filter changes. Switching projects or sessions refreshes that project's
scoped PRs too.
Search text filters sessions only. Active session rows and branch searches follow
the current Git branch of each session's checkout, including external switches.
Archived rows use their recorded session branch.

**Sessions** also lists chats on [Boat VMs](remote-machines.md). The server icon
and machine name identify the checkout. A new VM chat appears as soon as you
create it, even before its first message. Select any of the VM’s chats to
return to its transcript and draft.

**⌘J** (**Ctrl+J** on Linux) or the tiled **Conversation overview** button in
the toolbar shows only active conversations across open projects, including VMs.
A conversation appears while work is running or queued, or while a question or
approval is waiting for you. Once it’s idle, its tile disappears; you can still
find it and its draft in **Sessions**. A running card shows the latest update
from the current turn: an assistant message, a tool or subagent task, or the
prompt while the first reply is on its way. The status shows elapsed time when
the start is known. Questions and approvals take priority. Filter by title,
project or branch, or click **needs input** to highlight the next request.
Use the arrows and Return, or click a tile, to resume a conversation at its
reading position. Escape or the same shortcut returns to the previous view.
The sidebar filter and each session's draft stay independent.

The conversation heading carries its project's colour. Click the title to browse
and jump between prompts without typing a command or replacing the draft.

**Needs input** appears on a session row when its agent has a question or approval
waiting. In the open conversation, the same label appears beside the session title.
When there is no pending input, **PR #… · Changes requested** links directly to
review feedback on a branch that session worked on. Use **Back to session** to
return to the conversation and its draft.

**⇧⌘N** opens the launcher for local projects, worktrees and ready [Boat VMs](remote-machines.md).
Choose the provider and destination for the new session. **⌘N** reuses a local
project’s draft for the default provider chosen in Settings; on an idle VM it
starts a fresh chat on that checkout with the current provider. Each session retains an
independent draft and reading position. Hover a
local session to close it with **×**. A temporary notice names the archived session and
offers **Undo**; it expires after eight unengaged seconds and pauses while hovered,
keyboard-focused or restoring. Undo preserves newer navigation. Session actions and
custom context menus also offer archive/reconnect. Hover a local session row for its
**…** popover; actions belong to that row, including background sessions. Escape
returns focus to its button. Use the archive icon beside
**Sessions** to switch between active and archived sessions. The **+** beside
**Sessions**, just before the archive icon, does the same as **⌘N**.
**Refresh sessions** reloads active
session history and model, effort and agent catalogues across all open
projects and their worktrees, including catalogues for drafts and busy sessions.

Right-click projects, sessions, messages, files, tabs and pull requests for themed
context menus. Actions apply to the item you clicked, including background sessions
and files. Text fields offer Undo, Redo, Cut, Copy, Paste and Select all, preserving
their selection and editing history. **⇧F10** or the Menu key opens the focused
item's menu; arrows navigate, Enter chooses, and Escape or Tab dismisses it.

Use **Provider** beside the model picker between turns to change who answers
next. The conversation, draft and attachments stay in place. On the next send,
the new provider receives recent user and assistant messages as context. Earlier
responses keep their original provider labels. Switching does not change the
default provider in Settings.

Choose the model, reasoning effort and available agent in the composer. Selecting
a session automatically loads its catalogue when missing, including after a restart.
Effort and agent controls have distinct icons and labelled popouts with readable names,
selected checkmarks and options to return to the model/provider default.
The composer is docked below the transcript, with a softly tinted, top-lit surface
in light and dark themes. Conversation text ends above it. The model is the primary
setting; borderless labels with small chevrons wrap into rows in narrow panes,
with a separate action row below. Shortcut hints and full setting values appear
in tooltips. The primary **Send** / **Queue** button keeps equal 12-point right and
bottom insets. **Stop** is a separate labelled control beside it while working.
Sending creates a provider session when needed. Later selection changes apply
to the next message. Search models and star favourites in the model picker.
The anchored popover keeps its original session or Settings target while open. Unavailable
current models and saved favourites remain visible; arrow keys navigate the
windowed catalogue, including after Tab moves focus. Escape or an outside click
closes it; its footer can save the current model, effort and agent as provider defaults.
The duration beside the agent below a completed response measures elapsed time from the
original message through completion, including thinking, tool work and retries.
Restored responses use the original prompt's timestamp; loading earlier messages
fills in the duration when that prompt is outside the current history page.
Responses, thinking, typed Read/Run/Patch rows and shell activity
appear in the transcript with tool-specific icons, status and timing. Active labels
use a quiet left-to-right shimmer. Click a disclosure row or focus it and press
Space to reveal output and errors. Raw input arguments are omitted; the command,
filename or query stays in the heading. Successful commands show a tick, while
non-zero exit codes remain visible. Expanded results use a flat, lightly ruled
surface with selectable monospace text; file reads use syntax highlighting when
the language is recognised. The open icon beside the heading opens the file.
Each result has a copy action for its complete output, including content beyond
the preview. Long results scroll independently and offer **Show full output** /
**Show less** when truncated. Errors appear above logs with a labelled, coloured rule.
Patch previews open automatically and fit short changes to their content. Longer patches
use a compact scrollable preview with **Expand preview / Compact preview** controls.
File headers, unchanged lines and selections follow the selected theme; additions
and removals retain their status colours. Use the file chevron to collapse a file,
the open icon to view its source, the copy icon to copy the patch, or **…** beside
the tool heading for tool details.
Explicitly collapsed patches stay collapsed as output arrives. Internal reminders
are hidden from rows, timeline results and copied responses, while literal code stays intact. **Load earlier messages**
pages provider history while the visible transcript stays bounded.
Context compaction has its own transcript divider, including when the provider
supplies no summary. It shows running, completed, failed and interrupted states;
click a summary-bearing divider to read and copy its formatted context summary.
Running OpenCode background commands appear above the composer with three truncated
output lines, elapsed time, refresh and **Stop**. **Hide** reduces them to a command-count
row; **Show** restores the preview. Each session remembers this choice during the app
run, including after navigation and output updates. Hidden commands keep running.
**Output** opens a scrollable reader; **View all** lists multiple commands. The reader
keeps its original session and retains output after completion. Completed commands
also appear in the transcript.
The compact composer activity label shows working, thinking, responding, tools,
retry, input, background-waiting and stopping states, including between output events.
The same shimmer appears on running background commands, PR checks and update
checks. These indicators follow reduced-motion preferences.

## OpenCode swarms

In an idle OpenCode conversation in a local Git project or on a [prepared Boat runner](remote-machines.md#prepare-an-opencode-runner), choose **Start swarm** in
the heading. Enter a goal, choose **1–64 workers**, and set how many can write.
Select the prepared VMs under **Remote runners** and set the reader and writer
capacity of each. Capacity is per run. The launcher shows any shortfall.
Publish the orchestrator's HEAD on origin and check out that same
commit on each runner. Caelum verifies all runners before dispatch. Workers are
assigned round-robin within each role's capacity. Explorers on a VM share a
reading checkout; writers each get a separate worktree on their assigned VM.
No worker or worktree is created on the laptop.

**Swarm default** opens the searchable OpenCode model picker. **Automatic**
uses the agent profile's reported model, then the runner's default. **Override by
role** sets separate explorer and writer choices, including supported effort
levels. The lead keeps its own model.

![OpenCode swarm launcher with worker counts and model overrides](design/previews/rune-light-swarm-launch.png)

Open the lead’s **Swarm** board from chat, the sidebar or Overview. Click a
status to filter, search assignments or worktrees, or open a worker to read its
conversation, answer a scoped question or stop its turn. The board composer
addresses the lead, including while inspecting a worker. Replies appear in the
**Orchestrator** tab. Select worker numbers to set a model for their **next** turn.

Each assignment can name the other assignments whose evidence it needs. For
example, a writer waiting on explorer #2 can start as soon as #2 finishes its
current attempt with an `ACCEPTED` report and a runner slot is free. Its first
prompt includes that evidence. Unrelated explorers can keep working. An interim
message, a blocked report or a report from an earlier attempt does not release it.
Older plans without dependencies keep their explorer-first scheduling.

If a worker finishes without a receipt, Caelum checks its full final reply and
queues one **evidence request** for that attempt. It asks the same worker session
for an existing path, check result or commit, without rerunning the assignment.
The original report stays on the board. The roster shows when the request is
queued, waiting for input or a runner, or checking evidence. An explicit
`BLOCKED` or inconclusive reply keeps dependents waiting. Inspect the reason
before retrying the assignment. **Recover evidence** also works on older runs.

With two or more explorers, the team shares a notebook across checkouts and VMs.
Explorers can claim a question, post a finding with a `file:line` reference, or
ask a teammate to check it. For example, explorer #1 can post
`NOTE #1.1 ASK #2.1: Does the CLI override the default?` while it keeps reading.
Only #2 gets a live notification; its answer goes back to #1 before either needs
to finish. Any explorer can read the notebook, and later explorers get it with
their assignment. Notes do not release writers.

An accepted worker becomes **Available**. A later question addressed to that
explorer can wake it for a read-only follow-up in the same checkout. Use
`NOTE #1.1 ASK ANY: Which caller sets the default?` to let one other available
explorer claim the question. Up to six questions can share a turn. Public
findings and incoming answers do not wake idle workers. Recovery takes priority
for workers missing evidence.

Follow-ups share the run’s concurrency limit. **Messages** shows which worker
claimed a question, its linked answer, or whether no answer was confirmed.
Pausing holds new turns. Reconnection looks up the original inbox message
instead of resending it. A worker’s assignment report and accepted evidence
stay in place throughout the exchange.

When exploration settles, one explorer writes the **Explorer group report** for
the orchestrator, including confirmed findings, disagreements and coverage gaps.
This also works for explorer-only runs. If the reporter is unavailable, Caelum
publishes the saved findings and marks any unchecked assignments. Retrying an
explorer updates the same report. The group report and the lead’s final writer
review appear as ordinary replies in the
[lead’s transcript](design/previews/rune-dark-swarm-orchestrator.png).

Open **Messages** to follow the exchanges across the swarm, newest first. Search the
message text, or open a worker and choose **Messages** to filter by sender or
destination. Click a worker’s name to open its transcript once its session exists. Claims and
public findings are posted to **Shared notebook**. **Accepted by service** means
the addressed worker’s service acknowledged the message; it is not a read receipt.
**In assignment** identifies evidence carried in an acknowledged assignment prompt.
**Activity** also records assignment and worker lifecycle events.

Notebook questions have IDs such as `@2`. Answering with
`NOTE #2.1 ANSWER #1.1 @2: cli.rs:31 checks the explicit flag first` links the
answer to that question. Click the question or its answer to see the thread.
Older answers without a question ID remain separate. The timeline retains up to
256 notes from earlier attempts and prerequisite receipts for each worker’s last
eight acknowledged assignments containing prerequisites. Older runs can lack
posting times or receipts; a dash in the time column means the time is unknown.

![Swarm messages with a notebook exchange, assignment evidence and an unconfirmed handoff](design/previews/rune-dark-swarm-messages.png)

A worker can address one finding per peer using `HANDOFF #4: file:line — finding`
in its final report. Caelum delivers it to that worker's remote inbox for a
follow-up once its assignment is accepted and a slot is free. Its reply appears
on the handoff in **Messages**.
**Changes** shows each runner's writer patches and flags overlapping paths
between runners for integration. No merge is applied to the lead checkout.
When the run settles, **Send findings to lead** asks for a summary in lead chat.

![OpenCode swarm board with 50 workers and two requests for input](design/previews/rune-dark-swarm-board.png)

Reopening the board reconnects known workers by their OpenCode IDs. After a
restart, use **Resume queued assignments** to continue provisioning. Reconnection
does not resend accepted prompts. If OpenCode confirms a worker never received
its assignment, the board offers **Retry**. **Stop swarm** ends the run immediately
and requests interruption of reachable workers. A disconnected worker’s outcome
stays **Unconfirmed**. If Boat confirms a runner has stopped or disappeared, its
assignments stop; workers on other VMs can finish. Losing the lead VM or the last
runner ends the run.

You can archive a stopped swarm and delete it from the archive. If the lead VM
is offline, choose **Remove from this device…** in the session menu to remove the
local swarm and its drafts. This keeps any history still on the VMs.

## Drafts, queues and requests

Enter and the primary button send when idle or queue behind earlier work;
Shift+Enter inserts a newline. The editor grows naturally from 56 points as the
draft gets longer, up to a window-aware limit of 420 points, then scrolls
independently above the settings and actions. Shortening the draft reclaims space
for the conversation. Caret, selection and undo history stay in the native editor;
each session remembers its editor position during the app run. The transcript
stays above the dock and the edge remains neutral while editing.
Click **2 queued** (or focus it and
press Space) to expand queued messages; each session remembers its disclosure state.
Paused, saving and failed queues remain identifiable when collapsed. Local queue
entries capture their own settings and context; edit, reorder, remove, pause or
resume them. Failed entries return to the front with their original options.
OpenCode uses its provider-owned inbox during execution when settings are unchanged.
Those entries restore by message ID and support removal and admission/removal retry.
**Stop** or Escape interrupts the active turn and pauses its queue. Dropdowns,
dialogs, mentions, focused code selections and search surfaces consume Escape
before it reaches session cancellation.

Failed submissions stay separate from newer typing. Recovery retries once;
**Refresh session** explicitly retries again. Approvals and question
forms belong to the requesting session, including when another session is selected.
**Allow once** and **Deny** decide the current request. When Caelum recognizes
an exact command in the checkout root or a read of one named file, the card
shows the rule it can remember. **Allow similar in session** approves this
request and future matches in this provider session only. Each automatic
approval appears in the transcript. Click the rule count in the session heading
to inspect or remove a rule, or choose **Clear rules**. Restarting Caelum clears
all rules. Destructive, ambiguous and project-wide requests still need a decision.

Agent questions temporarily take over the composer's glass dock. Answer choices and
custom fields scroll inside it while **Submit answers** and **Dismiss** stay visible.
Tab and arrow keys navigate the form, **⌘Enter** submits, and Escape dismisses the
question. Multiple requests appear one at a time. Failed answers stay editable for
retry; once the provider resolves the question, the message draft returns with its
selection, undo history, attachments and reading position.

Drafts and pending sends save atomically before dispatch. Restored local queues pause.
An unacknowledged submission returns to the front of the paused queue; inspect
provider history before resuming because it may have been accepted before a crash.

## Composer context and commands

Use project-file drag/drop, caret-aware `@query` suggestions, or **Add to prompt** in the file
inspector to attach immutable text snapshots. Each message supports 16 snapshots,
each capped at 64 KiB; partial snapshots are marked. Selection context retains
its file and line range. Navigation during a file read keeps the attachment with
its originating draft. **#** finds session-related pull requests and captures their
context. Tab/Enter accepts a mention; Escape cancels it, including an in-flight read.
Surrounding text and Unicode caret positions are preserved.

Click an attachment chip to preview the captured snapshot; its separate **×**
removes it. File previews have a filename/path header, syntax-highlighted source
and line numbers matching the captured range. Short snapshots fit their content;
longer ones scroll. Text stays selectable, and **Copy** copies the exact snapshot.
A **Partial** label identifies truncated captures. Previews show the attached content
even if the source changes. Closing a preview returns to the draft and its editor
position. Pending file reads name each file and disable Send/Queue until they settle;
failed reads have a per-file error that can be dismissed. Attach again through the
same entry point to retry.

Pasting a GitHub issue, pull request, Actions run/job URL, or stack trace into a
session draft automatically creates a labelled chip. GitHub links share the
GitHub mark; stack traces use a stack icon. Click the
chip to preview the discussion, failed CI steps and log excerpt, or matching source
lines from the session’s checkout. Each snapshot is capped at 16 KiB. The curved
arrow puts the original paste back as text; **×** removes the chip. If a lookup
fails or you send while it’s loading, the pasted text stays intact.
[See the compact composer preview](design/previews/rune-light-composer-paste-small.png).

Paste or drop images for a thumbnail; open it to zoom and drag-pan the preview.
Images remain image payloads when sent or queued. User messages use right-aligned
Markdown bubbles with grouped file/image context and a hover/keyboard copy action.
Message and file context menus
provide copy, reuse and attachment actions. Up in an empty composer recalls the
last prompt; Shift+Tab cycles available OpenCode agents. The context meter shows
reported token usage and model capacity when available.

Type **/** to discover local and provider commands. `/new`, `/sessions`, `/models`, `/timeline`,
`/files`, `/changes` and `/settings` open native workflows. `/models` opens the
searchable model picker for the current session. `/variants` or bare `/effort`
opens the selected model’s effort choices; `/effort xhigh` selects an effort
directly, and `/effort default` restores the model default. Codex, OpenCode and
Antigravity support `/stats` and `/btw question` (`/ask` is an alias).
`/usage` shows subscription allowances for OpenCode and Antigravity.
`/sessions` searches the current project's Codex or OpenCode history, including archived
sessions; choose a result to load that conversation.

### Prompt templates

Save a Markdown file in `.caelum/commands/` in the checkout, or in
`~/.caelum/commands/` on your computer for use across projects. The filename
is the slash command. For example, `.caelum/commands/explain.md`:

```markdown
---
description: Explain a change for a particular audience
argument_hint: '<change> <audience>'
---
Explain $1 to $2. Include one example.
```

Type `/explain "the retry timer" maintainers` to send the expanded prompt.
`$1`, `$2`, … select arguments (quotes group words); `$ARGUMENTS` inserts the
whole argument text. Substitution is single-pass. Even a result that starts
with `/` is sent as a message. In the `/` menu, look for the **Template** badge;
Tab or click completes the name and Enter sends it.

Codex, OpenCode, Antigravity and Boat VM composers use the same syntax.
On a VM, checkout templates come from that VM. Checkout definitions take
precedence over user templates and provider commands; built-in names are
reserved. Discovery reads regular `.md` files up to 64 KiB and keeps up to
128 templates.

### Project config and presets

Add a `.caelum/config.toml` file in a repository root to share per-project
defaults, worktree setup commands and checkout runner presets:

```toml
[defaults]
provider = "codex"
model = "o3"
effort = "high"

[worktree]
setup = ["pnpm install", "direnv allow"]

[[runner.presets]]
name = "Check"
command = "make check"
```

New sessions in the project inherit `[defaults]` when the provider is available.
Named `[[runner.presets]]` entries appear as quick-run buttons in the checkout
command runner. Worktree `setup` commands require explicit approval the first
time a repository's setup list is seen; choosing **Trust & Run** remembers the
exact command list's fingerprint and runs it automatically for future worktrees
unless the setup commands change.

Type `/fork` in an idle conversation to branch its history into a new session in
the same checkout. Press Enter for the newest turn, or use ↑/↓, search, and
**Earlier turns** to choose a different endpoint. The fork includes the chosen
turn's reply, starts with its own empty draft, and does not change project files.
The original keeps its draft and attachments. Resolve queued prompts and pending
input requests before forking. Codex requires CLI 0.143.0 or newer.

Other conversation controls are available from the same `/` menu:

- **`/rename <title>`** saves the title with the provider. Bare `/rename` opens
  a title editor. Caelum pins the explicit title across refreshes and restarts;
  another `/rename` replaces it.
- **`/edit`** branches *before* the chosen prompt. The new session opens with
  that prompt and its available attachment snapshots in an editable draft.
  Edit it and press Send when ready. Neither the original prompt nor its later
  replies are changed. If a provider attachment cannot be replayed faithfully,
  the operation reports why instead of dropping it or rereading a changed file.
- **`/rewind`** previews which prompt and subsequent history will be removed
  from the **current session**. Escape cancels; selecting the prompt alone
  changes nothing. **Rewind conversation only** leaves the checkout untouched.
  OpenCode uses its snapshot paths and Codex uses Caelum's pre-turn Git
  checkpoints when available to offer **Rewind and restore files**, which
  updates the shared checkout. Resolve running work, pending input and queued
  prompts first.
- **`/checkpoints`** opens the Git checkpoints viewer for any provider (Codex,
  OpenCode and Antigravity). Before each turn in a local Git repository, Caelum
  captures a hidden working-tree snapshot under `refs/caelum/checkpoints/` using
  a temporary index (leaving your real Git index, HEAD and stash untouched).
  Select any checkpoint to inspect its unified diff against the current checkout
  or restore files back to that point.
- **`/export md`** (or `/export`) saves a readable transcript: visible messages,
  reported tool input/output and attachment references. **`/export json`** saves
  the structured provider records, including stored attachment data. Both
  read *all* pages of provider history, not just the visible page. A failed,
  changing or over-limit (128 MiB) export leaves the chosen file untouched.
  Unsent drafts, queued local input and checkout files are not exported.

Session-row menus also offer rename and export; the context menu on a saved
user prompt offers edit and rewind at that prompt. Completion and errors belong
to the original session even if you switch conversations. See the
[Codex](codex.md) and [OpenCode](opencode.md) provider notes for version limits.

Side questions preserve the main draft, attachments and history. Codex uses a
disposable read-only thread; Antigravity uses a sandboxed plan-mode session in
a temporary project and profile. Both receive at most 12 recent user/assistant
excerpts plus the question and its own attachments. Escape closes the question.
OpenCode uses its existing session-context generation API. Timeline groups
prompts by date, shows excerpts and highlights search matches. Use ↑/↓ and Enter to
jump back to a prompt; loading older history preserves its identity.

Use `/stats` or **Statistics** in the command palette to filter by date, project
and provider, including Boat. OpenCode server history takes precedence over
locally observed OpenCode turns. Other providers and offline OpenCode use
completed turns observed by Caelum. Observed time is summed turn duration;
concurrent turns can overlap. Native and managed VM turns belong to their Boat
checkout. Activity dates are UTC.

Turn measurements live in `usage-v1.sqlite3` beside `branches.sqlite3`, with no
prompts or replies. When a provider omits token usage, Caelum approximates one
token per four visible message bytes. Costs use reported USD when available,
otherwise a known model’s standard API rates; they are not subscription charges.
Unpriced turns are marked and excluded from cost totals.

## Files, changes and worktrees

The toolbar’s **…** workspace menu offers **Find a file…** (**⌘P**) and
**View local changes** (`/changes`). Both open the resizable side inspector for
the active checkout. Use **Files** to search by filename or content and attach
context; use **Changes** for edits not yet committed. For PR feedback, open the
pull request in the main review screen. Directories and results are paged,
previews are read-only with syntax highlighting, virtualized lines and **⌘F**
source search. Filename tabs use an active underline and reveal their close button
on hover or keyboard focus. Arrow keys switch tabs; Tab reaches the focused tab's
close button, and closing it returns focus to a remaining tab. Tabs, folders and
reading positions persist. Native checkout watches,
provider/tool events, **Refresh** and foreground activation reload files and Changes
while preserving position. Repeated edits and staging coalesce; an edit during an
in-flight refresh schedules another read. Linked-worktree Git metadata is watched too.
Select lines and choose **Add selection** to attach them to the prompt. Files, local staged/unstaged/untracked
changes and continuous PR review share the same native code/diff surfaces.

Expand **Worktrees** beneath a project to see the worktrees created
through Caelum. The section is hidden when that project has no Caelum worktrees.
Indented folder names and a connecting line show which project
owns each worktree. Rows show the current worktree and working, queued or unread
activity; hover for the branch and full path. Click a worktree to restore its
session, draft and reading position. The project row recalls the project's last
conversation; **Open project folder** in its worktree manager selects the original checkout.
Arrow keys and Enter also navigate the list. Disclosure choices persist.
Right-click a worktree in the sidebar, manager or new-session launcher and choose
**Delete worktree** to remove it.
Caelum remembers created worktrees across restarts and storage-directory changes,
and recognises older worktrees in that project's Caelum storage folder.
Use **Refresh worktrees** to update the list, or **… → Manage worktrees** for a
compact list with the parent project's name and path, creation and removal actions.

Use a project's branch icon or **New worktree** in its manager
to open the creation form. Replace the selected suggested branch, search the starting
branch and review the destination, then press Enter or **Create worktree**. The form
keeps its original project and provider. The new-session launcher groups Caelum
worktrees beneath their parent project, including while searching, and offers
creation and management beside each project. Change the parent directory in Settings;
the default storage is under
`~/.caelum/worktrees`. Each checkout keeps its own sessions and drafts. Removing
a checkout preserves its branch and commits; active work and dirty/locked Git
checkouts prevent removal.

PR review has **Overview** and **Files changed** tabs. Its compact header identifies
the reviewed repository and PR, with source → destination branches and change counts.
Overview puts checks, review status, branch readiness and merge actions above the
description and discussion. Files changed keeps searchable file/thread
navigation beside the continuous diff; the file list can be collapsed in compact windows.
Inline feedback, collapsed resolved threads, outdated context and missing/binary
patches remain available. Open reviews refresh every 30 seconds and preserve their
reading position across refreshes, pagination and tab changes. The pinned
**Address selected comments** action starts a new turn in the displayed destination
session, preserving its independent draft and attachments. This bar appears only
while comments are selected. See
[pull requests](pull-requests.md) for feedback and merging.

## Appearance and window lifecycle

Open **… → Settings…** in the workspace toolbar, or press **⌘,**. In **Appearance**,
choose System, Light or Dark and a theme family (Caelum, Vercel, Catppuccin, Nord
or Tokyo Night). Use the theme’s default accent or choose one of six colours.
Settings has five pages: Appearance, Providers, Worktrees, Notifications and About,
with keyboard-navigable sections and compact,
page-sized panels. Switching sections resets the page's scroll position. Provider
defaults/favourites, notification visibility and sounds, worktree storage, legacy settings import and persistence
retry live here. Unread state persists and clears only when the loaded conversation
is visible and following the latest messages.
About brings together the app version and platform, project links, and a manual
update check. Available updates open in your browser; the page also offers a
copyable app-details summary and legacy preferences import. Update failures can
be retried directly from the status panel.
The default Caelum palette keeps surfaces neutral, with colour in selection markers,
tab underlines, focus borders, status icons, links and primary actions.
Choose **Vercel** for a monochrome theme with a pure-black workspace and sidebar,
subtly raised panels, and a soft hairline sidebar divider with fading ends. Its light
variant follows Light/System appearance. Selecting Vercel starts with the theme's
monochrome accent; other accents remain available. The former **Black backgrounds**
setting migrates to Vercel.

Closing the window keeps sessions running. Clicking the Dock icon or opening
a project through the CLI brings it back. **⌘Q** quits and saves the latest drafts.

| Shortcut | Action |
| --- | --- |
| Enter / ⌘Enter | Send or queue |
| Shift+Enter | Newline |
| Escape | Dismiss the current surface, otherwise stop active work |
| ⌘O / ⌘N | Open project / new session |
| ⇧⌘N | Project/provider launcher |
| ⌘K | Search sessions |
| ⌘L | Focus composer |
| ⌘\\ / ⇧⌘B | Toggle sidebar |
| ⌥⌘I | Toggle inspector |
| ⌘P | Files/search |
| ⇧⌘F | Content search |
| ⌘F | Search the open source file |
| Shift+Tab | Cycle OpenCode agent in the composer |
| ⌘, | Settings |

## Saved data

State lives in `~/.caelum/workspace-v1.json`, with branch attribution in the
adjacent `branches.sqlite3`. First launch imports the native evaluation snapshot
if present, otherwise the legacy desktop workspace database. Sources are retained;
provider conversations remain with the provider. Exported `caelum.settings.v1`
JSON can be imported from Settings. See [migration details](design/rune-migration.md)
for source paths, overrides and the remaining workflow gaps.
