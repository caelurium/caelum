# Desktop guide

## Projects and sessions

Open a project with **⌘O** or `caelum /path/to/project`. The
[project switcher](design/previews/rune-dark-project-switcher-small.png) above
the session list shows the selected project’s name, or **General** for a chat
without a project. Choose a project name to resume its main checkout. Click
the count on the right to reveal its worktrees and VMs, or
[search by branch](design/previews/rune-light-project-switcher-search-small.png)
without expanding the project.

To run the project on a saved SSH machine, open the composer’s
[execution target menu](design/previews/rune-dark-ssh-project-target-small.png)
and choose the machine. The project switcher’s **…** menu holds folder,
worktree and remote machine actions.

On **Home**, the destination control above the draft opens the same picker.
Choosing a local checkout or **General** keeps the text and attachments in place.
**Continue draft on VM…** asks you to confirm the machine before copying the
draft text there. Attachments stay on this device.

Right-click a project in the picker to reorder or close it. Closing retains
its sessions, drafts, attachments, queues and running work.

The sidebar shows all open projects by default. Pinned sessions come first
and show their project names. Other sessions, including those on worktrees
and VMs, sit under [project headings](design/previews/rune-light-session-feed.png)
in activity order. General and standalone SSH checkouts count as groups too.
With just one project, the headings show time periods instead.

[Drag a heading](design/previews/rune-dark-session-feed-drag-small.png), including
**General**, or [right-click it](design/previews/rune-light-session-feed-reorder-small.png)
and choose **Move project up** or **Move project down**. With a heading or one
of its sessions focused, use **⌥↑** or **⌥↓** (**Alt** on Linux). Caelum saves
the order across restarts. To restore automatic ordering, right-click a heading
and choose **Sort projects by activity**.

A check marks the selected project, even when its
[group is folded](design/previews/rune-dark-session-feed-group-collapsed-small.png).
In a split, the selection follows the focused pane. Each project heading stays
in view as you scroll through its sessions. Click it to toggle the group,
or press Left from a session to fold the group and Right to reopen it.
Search includes sessions under folded headings.

Change **Settings → Appearance → Sidebar sessions** to **Current project** to
follow the selected project and its worktrees. On Home the feed follows the
draft destination. **⌘F** searches session titles, projects, providers, branches
and worktrees within the feed; **⌘K** opens the command palette. Closed
projects and archived sessions stay out of the active feed. Recent activity is
saved, and streaming tokens or selecting a session do not change its recency.
Active sessions follow the checkout’s current Git branch, including external
switches; archived sessions keep their recorded branch.

The sidebar also lists chats on [Boat VMs and SSH machines](remote-machines.md).
For SSH chats, hover over the [machine icon or name](design/previews/rune-dark-ssh-session-hover-small.png)
to see the full address, checkout path and branch.
A new VM chat appears before you send its first message. Select a chat to
return to its transcript and draft. In **Settings → Remote machines**, use
**Add SSH machine…** for a host you manage or **Create VM…** under **Boat**.

**Overview** (**⌘J**, **Ctrl+J** on Linux) groups sessions across checkouts,
including VMs. **Waiting for you** puts questions and approvals first. Click
the waiting count to highlight the next request, or use the running and settled
counts to filter the list. While other sessions are waiting or running, three or
more settled sessions start collapsed. Expand **Settled** or search to find them.
Expand **Activity & usage** for the 14-day activity chart, machines and provider
allowances. Select a session to return to its reading position, or press Escape
to go back without changing your draft. Overview and pull request review
temporarily tuck away the sidebar, inspector and terminal. In Overview, use
the sidebar toggle to reopen the session list beside the dashboard. You can
resize it or open Files or Terminal. Returning to the conversation restores
the previous layout.

When the titlebar fills up, scroll the tabs or open the chevron beside **+** to
choose a thread by title, project and provider. Closing a tab keeps the session
in the sidebar. The clock beside the tabs opens **Timeline** to find a prompt
or reply without replacing your draft.

**Needs input** appears on a session row when its agent has a question or approval
waiting. In the open conversation, the same label appears beside the session title.
When there is no pending input, **PR #… · Changes requested** links directly to
review feedback on a branch that session worked on. Use **Back to session** to
return to the conversation and its draft.

In a conversation, **⇧⌘N** opens the new-session launcher for local projects,
worktrees, SSH machines and ready [Boat VMs](remote-machines.md). Choose a
provider and destination there. **⌘N** and the titlebar **+** use the displayed checkout
and provider, keeping an unsent draft in its tab. Each session retains its own
draft and reading position.

[Hover a local session](design/previews/rune-dark-session-feed-hover-small.png)
or focus it with the keyboard to see its actions in place of the timestamp.
Click **×** to archive the session. A temporary notice names the archived session
and offers **Undo**; it expires after eight unengaged seconds and pauses while hovered,
keyboard-focused or restoring. Undo preserves newer navigation. A local session’s
**…** button and its right-click menu offer the same actions, including split,
export and archive. Actions belong to the clicked row, including background
sessions. Escape returns focus to the control that opened the menu. Use the
archive icon above the thread list to switch between active and archived
sessions. The sidebar **+** uses the local project’s default provider or the
current VM. **Refresh sessions** reloads active session history and model,
effort and agent catalogues across all open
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
The composer is docked below the transcript. Its controls share a single row
when they fit. In narrow panes, the context meter, model, effort and send
actions move together to a second row. Shortcut hints and full setting values appear
in tooltips. **Stop** sits beside **Queue** while the agent is working.
Sending creates a provider session when needed. Later selection changes apply
to the next message. Search models and star favourites in the model picker.
The anchored popover keeps its original session or Settings target while open. Unavailable
current models and saved favourites remain visible; arrow keys navigate the
windowed catalogue, including after Tab moves focus. Escape or an outside click
closes it; its footer can save the current model, effort and agent as provider defaults.
Hover a response or Tab to its actions to copy, fork or bookmark it.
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

After a turn, open a file under the reply to inspect its [recorded change](design/previews/rune-dark-turn-summary-diff.png).
Three or more files fold into one row. **Review** opens the whole turn;
**Review all** expands the inspector around the selected file. On narrow windows,
even a single file opens as a page. These patches come from the turn, so later
edits in the checkout only affect **Changes**.

Choose **Add patch** to attach the snapshot to the original draft. Select line
numbers in the diff to **Add selection** instead. **Back** or Escape returns
to the same place in the conversation.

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

## Drafts, queues and requests

Enter and the primary button send when idle or queue behind earlier work;
Shift+Enter inserts a newline. The editor grows naturally from 56 points as the
draft gets longer, up to a window-aware limit of 420 points, then scrolls
independently above the settings and actions. Shortening the draft reclaims space
for the conversation. Caret, selection and undo history stay in the native editor;
each session remembers its editor position during the app run. The transcript
stays above the dock and a subtle border marks focus.
Click **2 queued** or focus it and press Space to see messages in delivery order.
Hover a row or press Tab to reach its actions. The count stays visible as you
scroll. With focus in the queue, Escape collapses it and returns focus to the
count. Each session remembers whether its queue is open.
Paused, saving, removing and failed states stay visible when collapsed. Local queue
entries capture their own settings and context; edit, reorder, remove, pause or
resume them. Failed entries return to the front with their original options.
OpenCode uses its provider-owned inbox during execution when settings are unchanged.
Those entries restore by message ID and support removal and admission/removal retry.
**Stop** or Escape interrupts the active turn and pauses its queue. An expanded
queue with focus, dropdowns, dialogs, mentions, focused code selections and
search surfaces consume Escape before it reaches session cancellation.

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

Background approvals show the requesting project and session below the sidebar
list. When the sidebar is hidden, they move to the bottom of the workspace,
leaving the shell and its controls visible.

Agent questions temporarily replace the composer. Answer choices and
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
Images remain image payloads when sent or queued. Prompts sit on the same left
edge as replies, with a subtle rule, grouped attachments and a copy action
available on hover or keyboard focus.
Message and file context menus
provide copy, reuse and attachment actions. Up in an empty composer recalls the
last prompt; Shift+Tab cycles available OpenCode agents. The context meter shows
reported token usage and model capacity when available.

Use a `mermaid` fenced code block to show a diagram in a conversation or a
Markdown file preview. An unlabelled fence can also start with a diagram
declaration such as `flowchart LR`. Fences labelled as another language stay
code. Flowcharts, sequence, state, class and entity-relationship diagrams render
locally in the current theme. Wide or tall diagrams scale to fit the image
budget; **Actual size** in the expanded viewer uses the original layout size.
Open fences and malformed, unsupported or overly complex definitions stay
readable as code. Use **Source** to inspect the definition,
the copy buttons to copy text or an image, or click the diagram to zoom and pan.
For an opt-in `/diagram` shortcut, save “Draw $ARGUMENTS in a fenced Mermaid
code block, not ASCII art.” in `.caelum/commands/diagram.md` (see
[prompt templates](#prompt-templates)).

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
OpenCode uses its existing session-context generation API.

**Timeline** opens at your reading position. The filled dot marks the current
turn. Times and day breaks use your local time zone when the provider records
a timestamp. Search loaded prompts and replies, or use the bookmark icon in
the search field to show only saved messages. Press ↑/↓ and Enter to jump to
the selected message. **Earlier turns** at the top loads more history.

Use `/stats` or **Statistics** in the command palette to filter by date, project
and provider, including Boat. OpenCode server history takes precedence over
locally observed OpenCode turns. Other providers and offline OpenCode use
completed turns observed by Caelum. Observed time is summed turn duration;
concurrent turns can overlap. Native and managed VM turns belong to their Boat
checkout. Activity dates are UTC. Hover a bar or use the arrow keys in the chart
to inspect a day. The total and peak below the bars cover the displayed dates
(up to 60 days). The token breakdown and per-model usage cover the full filter.

Turn measurements live in `usage-v1.sqlite3` beside `branches.sqlite3`, with no
prompts or replies. When a provider omits token usage, Caelum approximates one
token per four visible message bytes. Costs use reported USD when available,
otherwise a known model’s standard API rates; they are not subscription charges.
Unpriced turns are marked and excluded from cost totals.

## Files, changes, Terminal and worktrees

Press **Control + backtick** or choose **… → Open Terminal** to focus a shell in
the current checkout. **Open Terminal** is also in the command palette. The pane
opens on the right. Drag its left edge to resize it or double-click that edge
to reset the width. In a narrow window, opening Terminal or the inspector
temporarily tucks the sidebar away. Use the sidebar toggle to show it over
the left column. Your previous sidebar layout
returns when there is room again. With Terminal open, Files and Changes can
use the left column. Press the shortcut again to hide the terminal. The shell
keeps running and retains its scrollback.
In the shell, **Control+C** interrupts the foreground command and **Esc** goes
to the running program. On Linux, **Ctrl+Shift+C/V** copies or pastes.

Opening Terminal reuses a running shell or starts a new one. New local tabs on
macOS and Linux use the shell configured for your account. On macOS it starts
as a login shell and reads your profile. **+** opens another shell in the same
checkout, up to six tabs. A dot beside the selected tab name or number means
its shell has exited. If all six have exited, close one to make room.
Closing the last tab hides the pane and returns focus to the workspace.
VM shells use the checkout’s SSH connection. If it disconnects, you can still
read the transcript; reconnect to open a new shell.
**Run checkout command** remains the one-shot runner for attaching output.

The toolbar’s **…** workspace menu offers **Find a file…** (**⌘P**) and
**View local changes** (`/changes`). Both open the resizable side inspector for
the active checkout. Use **Files** to search by filename or content and attach
context; use **Changes** for edits not yet committed. For PR feedback, open the
pull request in the main review screen. Directories and results are paged,
source previews are read-only with syntax highlighting, virtualized lines and
**⌘F** search. Markdown files also offer a rendered preview; switch back to
source to select lines for the prompt. The selected tab has an underline and a
close button. Other tabs reveal their close button on hover or keyboard focus.
When names repeat or space runs short, the **Open files** chevron lists files
with their parent folders. Arrow keys switch tabs; Tab reaches the focused tab's
close button, and closing it returns focus to a remaining tab. Tabs, folders and
reading positions persist. Native checkout watches,
provider/tool events, **Refresh** and foreground activation reload files and Changes
while preserving position. Repeated edits and staging coalesce; an edit during an
in-flight refresh schedules another read. Linked-worktree Git metadata is watched too.
Select lines and choose **Add selection** to attach them to the prompt. Files, local staged/unstaged/untracked
changes and continuous PR review share the same native code/diff surfaces.

Expand a project in the project switcher to see its worktrees, or search by branch.
Selecting a worktree restores its session, draft and reading position. In the
worktree manager, **Merged**, **Closed** and **Idle** identify worktrees whose
pull request has finished or which have been clean and idle beyond the configured threshold.
Use the **…** menu on a worktree row or right-click a worktree in the picker,
manager or new-session launcher. You can copy the path, open a split, rename a
managed worktree or choose **Delete worktree** to remove the checkout.
If Git finds local changes, untracked files or ignored files, Caelum shows the
checkout path and branch (or detached HEAD). Choose
[**Discard and delete**](design/previews/rune-dark-worktree-discard-small.png)
to permanently remove those files without stashing or committing them. Choose
**Cancel** or press Escape to keep the checkout. Deleting a worktree keeps its
branch, including unpushed commits. This also works for worktrees created outside
Caelum.

Caelum remembers created worktrees across restarts and storage-directory changes,
and recognises older worktrees in that project's Caelum storage folder.
Use **Refresh worktrees** to update the list and cleanup eligibility, or
**… → Manage worktrees** for a compact list with the parent project's name and
path, creation and removal actions.

In the manager, **Prune merged…** captures the current eligible worktrees and
shows each exact path and branch before anything is removed. **All branches and
commits are kept**; only the checkout directories are deleted. The preview also
lists every skipped worktree with its reason, such as uncommitted changes,
untracked files, unpushed commits, a running or queued agent turn, a running checkout
command, a Git lock or an unavailable checkout. Eligibility is checked again
immediately before deletion. Files ignored by Git, such as build outputs, do not
block pruning and are removed with the checkout. After a manual or automatic
cleanup, the manager reports removed and skipped worktrees. Clean merged
worktrees can also be pruned weekly from
**Settings → Worktrees**, which explains the same safety rules and keeps the
results in the manager. Custom worktree storage locations are supported; Caelum
only prunes checkouts it created and still owns for the project.

Use a project's branch icon or **New worktree** in its manager
to open the creation form. Replace the selected suggested branch, search the starting
branch and review the destination, then press Enter or **Create worktree**. The form
keeps its original project and provider. The new-session launcher groups Caelum
worktrees beneath their parent project, including while searching, and offers
creation and management beside each project. Change the parent directory in Settings;
the default storage is under
`~/.caelum/worktrees`. Each checkout keeps its own sessions and drafts.
The main checkout, Git-locked worktrees and checkouts with active work,
queued prompts, drafts or attachments are protected from deletion.

PR review has **Overview** and **Files changed** tabs. Its compact header identifies
the reviewed repository and PR, with source → destination branches and change counts.
In [Overview](design/previews/rune-light-overview.png), checks and merge actions
stay beside the description and discussion, or move above them in a narrow pane.
Expand **Checks** to open a run or inspect a failed job. Files changed keeps searchable file/thread
navigation beside the continuous diff; the file list can be collapsed in compact windows.
Inline feedback, collapsed resolved threads, outdated context and missing/binary
patches remain available. Open reviews refresh every 30 seconds and preserve their
reading position across refreshes, pagination and tab changes. The pinned
**Address selected comments** action starts a new turn in the displayed destination
session, preserving its independent draft and attachments. This bar appears only
while comments are selected. See
[pull requests](pull-requests.md) for feedback and merging.

## Appearance and window lifecycle

Open **Settings** at the foot of the sidebar, use **… → Settings…** in the
workspace toolbar, or press **⌘,**. In **Appearance**,
choose System, Light or Dark. The **Light theme** and **Dark theme** menus each
offer Caelum, Vercel, Linear, Catppuccin, Nord and Tokyo Night. Use the theme’s
default accent or choose one of six colours.

Use **…** beside **Appearance** for **Copy JSON**, **Import theme JSON…** or
**Reset appearance**. Settings search can take you straight to each action.
New installations and **Reset appearance** use **Vercel** in both modes. It pairs a
pure-black dark workspace with a white light workspace and monochrome controls.
Saved theme choices take precedence. The former **Black backgrounds** setting
migrates to Vercel. Switching to Vercel also selects its default accent.
Under **Fonts**, enter a UI or code font and choose **Apply**. Clear either
field and apply to restore its bundled default: Inter for the interface and
conversations, OpenMono for code, diffs, the terminal and short technical labels.

Settings has keyboard-navigable pages for Appearance, Providers, Remote machines,
Worktrees, Notifications and About, with compact,
page-sized panels. Switching sections resets the page's scroll position. Provider
defaults/favourites, notification visibility and sounds, worktree storage and
cleanup policy, legacy settings import and persistence retry live here.
**Worktrees** sets the stale threshold (7, 14 or 30 idle days) and opts into a
weekly cleanup that removes only clean worktrees whose pull request was merged;
it never removes dirty, unpushed, locked or busy worktrees. Unread state persists and clears only when the loaded conversation
is visible and following the latest messages.
About brings together the app version and platform, project links, and a manual
update check. Available updates open in your browser; the page also offers a
copyable app-details summary and legacy preferences import. Update failures can
be retried directly from the status panel.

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
| ⌥↑ / ⌥↓ | Move the focused sidebar project up / down |
| ⌥⌘I | Toggle inspector |
| Control + backtick | Show or hide the checkout terminal |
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
