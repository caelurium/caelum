# Desktop guide

## Start a session

If you haven’t installed Caelum and a coding agent yet, [start here](../README.md#get-started).
Shortcuts below use **⌘** on macOS. On Linux, use **Ctrl** instead.

1. Select **Home** in the sidebar. Press **⌘O** or choose **Open folder…**
   in the project picker above the message field. If you already have projects,
   look under **…** in the picker.
2. Check the folder name before sending. **No project** means the chat isn’t
   attached to a project. Choose a folder if you want to attach project files.
3. Choose your provider in the message toolbar and leave the target on **Local**
   to run on this computer. If only one provider is installed, Caelum can use it directly.
4. Type a question and press **Enter**. Use **Shift+Enter** for a new line.
   If the agent asks for permission, review the request in the conversation.

Select the conversation in the sidebar to continue it. Return to **Home** to
start a separate conversation. Switching local folders on Home keeps your
unsent text and attachments.

To clone locally, paste an HTTPS or SSH Git URL or GitHub `owner/repo` into
**⌘K** or the project picker. You can also choose **Clone repository…** on
an empty Home. Check the destination, then select **Clone & Open**. Change
the default `~/Projects` folder under **Settings → Worktrees → Local clone
directory**. Use Git credentials or an SSH key configured on this computer;
links containing passwords or tokens aren’t accepted.

Caelum offers **Open existing project** for a matching checkout. A different
folder at the destination is never replaced. Cancel stops the clone and
leaves the form ready to retry. A fresh checkout uses the same setup approval
as a new worktree.

[Projects](#projects-and-sessions) · [Drafts and queues](#drafts-queues-and-requests) ·
[Commands](#composer-context-and-commands) · [Files and worktrees](#files-changes-terminal-and-worktrees) ·
[Monitors](#monitors) · [Settings](#appearance-and-window-lifecycle) · [Shortcuts](#shortcuts)

## First-session troubleshooting

- **Folder missing from the picker.** Search filters existing projects.
  Press **⌘O** to add a folder from disk.
- **Settings → Providers says “No project open”.** Open a folder first, then
  return to this page to see its models and agents.
- **Provider missing or unavailable.** Open **Settings → Providers** from
  the affected checkout and choose **Diagnose**. Check the machine, directory,
  provider, version and sign-in results, then choose **Retry** after fixing a
  problem. **Unsupported** means there is no read-only check; **Not checked**
  means a prerequisite failed. **Copy redacted summary** omits machine names,
  paths and command output.
  If the local CLI is missing, click **Copy**, run the command in a terminal,
  then click **Refresh**. For [OpenCode](opencode.md#setup), enter `/connect`
  in the terminal interface to sign in. If the CLI works in your shell, check
  the app’s `PATH`, especially on [Linux](linux.md#install-and-update).
- **“This workspace is already open, or cannot be locked”.** Check for another
  copy of Caelum using the same saved workspace. On macOS, **⌘Q** quits the
  app; closing the window leaves it running. If no other copy is running,
  check that you can write to the [saved data directory](#saved-data).

## Projects and sessions

Select **Chats** for conversations without a project, or **Projects** for
folders, worktrees and remote sessions. Each list remembers where you left
off. Search, pins and archived sessions are specific to the list. A dot on
the other destination means a session needs your input.

From **Home**, send with **No project** to start in **Chats**, or choose a
folder to start in **Projects**. Attaching a chat to a project moves it there.

Open a project with **⌘O**. On macOS, the optional [CLI](cli.md) can also
open the current directory with `caelum .`. The
[project switcher](design/previews/rune-dark-project-switcher-small.png) above
the session list reads **All projects** when the list is grouped by project.
In a single project it shows the project name.
Choose a project name to resume its main checkout. Click
the count on the right to reveal its worktrees and VMs, or
[search by branch](design/previews/rune-light-project-switcher-search-small.png)
without expanding the project.

To run the project on a saved SSH machine, open the composer’s
[execution target menu](design/previews/rune-dark-ssh-project-target-small.png)
and choose the machine. Caelum [clones the project on the host](remote-machines.md#switch-a-project-between-your-laptop-and-a-host)
when needed and reopens the same checkout on later visits. The project
switcher’s **…** menu holds folder, worktree and remote machine actions.

On **Home**, the destination control above the draft opens the same picker.
**Continue draft on VM…** asks you to confirm the machine before copying the
draft text there. Attachments stay on this device.

Hover over a project heading in the sidebar or a project in the switcher
and click **×**. You can also right-click the project name and choose
**Close project**. This removes the project and its worktrees from the
sidebar. Running work continues. Reopen the folder with **⌘O** to return
to your sessions, drafts, attachments and queues.

### Find and organize sessions

Drag the right edge of the sidebar to resize it.
**Chats** groups conversations by **Pinned**, **Today**, **Yesterday** and
**Earlier**. **Projects** defaults to **All projects**.
Choose **Settings → Appearance → Sidebar sessions → Current project** to
show just the selected project and its worktrees. On Home this setting follows
the draft destination.

Pinned sessions come first and show their project names. Other sessions,
including those on worktrees and VMs, sit under
[project headings](design/previews/rune-light-session-feed.png)
in activity order. Standalone SSH checkouts on the same saved machine share
one heading. Each row shows its folder and branch. Checkouts paired with an
open local project appear under that project.
With just one project, the headings show time periods instead. While you browse
with the pointer or arrow keys, activity updates in place. Automatic sorting
resumes when you leave the list.

[Drag a heading](design/previews/rune-dark-session-feed-drag-small.png)
or [right-click it](design/previews/rune-light-session-feed-reorder-small.png)
and choose **Move project up** or **Move project down**. With a heading or one
of its sessions focused, use **⌥↑** or **⌥↓** (**Alt** on Linux). Caelum saves
the order across restarts. To restore automatic ordering, right-click a heading
and choose **Sort projects by activity**.

A check marks the selected project, even when its
[group is folded](design/previews/rune-dark-session-feed-group-collapsed-small.png).
In a split, the selection follows the focused pane. Each project heading stays
in view as you scroll through its sessions. Click it to toggle the group,
or press Left from a session to fold the group and Right to reopen it.
**Option-click** a heading (**Alt-click** on Linux) to fold the other projects.
Repeat it to expand all projects. Pinned sessions stay in place.
[Folded groups](design/previews/rune-light-overview-sidebar-folded-small.png)
show an amber dot for work that needs attention, a spinner for running work
or a dot for unread replies, in that order. Hover over the heading for a
breakdown. The number on the right counts all sessions in the group.
Search includes sessions under folded headings.

**⌘F** searches session titles, progress, next steps, projects, providers, branches
and worktrees within the feed; **⌘K** opens the command palette. Closed
projects and archived sessions stay out of the active feed. Recent activity is
saved, and streaming tokens or selecting a session do not change its recency.
Active sessions follow the checkout’s current Git branch, including external
switches; archived sessions keep their recorded branch.

[Session rows](design/previews/rune-dark-session-feed-details-small.png) show the
current step or last outcome below the title. The bottom line shows the branch
or PR alongside live activity such as **Reading…** or **Editing…**. After you
switch away, **Draft** marks unsent text or attachments, and **2 queued** counts
follow-ups. A dot marks unread replies. To come back to a session later,
right-click it and choose **Mark as unread**. Open it again to read it, or
choose **Mark as read** to clear the reminder without switching sessions.
Hover over the session title for the
provider, model and full progress, or a PR number for its title and branch.

For more specific labels, open **Settings → Providers**, choose the provider and
select a model under **Session titles and progress**. Caelum asks that model for
a short title when the goal changes, a progress line, and a next step if one
was mentioned. Hover over a session title or tab to catch up. The last successful
outcome is saved, so reopening a session costs nothing. `/rename` keeps your
chosen title while progress continues to update.

Choosing a model enables additional calls that may incur usage charges. Caelum
sends excerpts of recent user and assistant messages, excluding tool output and
attachments, at turn start, on updates at most once a minute, and on success.
The conversation model stays separate. Native remote checkouts have their own
settings. Choose **Provider titles** (the default) to turn off these extra calls.

Sessions started with **Fix in child session** show [**Child of** and the parent
title](design/previews/rune-dark-session-feed-child-small.png). When a child
appears next to its parent, its title is indented under the parent. Hover over the
arrow or label for the [full parent title, PR, check and branch](design/previews/rune-light-session-feed-child-hover-small.png).
Search for `child #95` to find child sessions from PR #95, even after a rename.

The sidebar also lists chats on [Boat VMs and SSH machines](remote-machines.md).
Hover over the machine name or folder for the project and branch. On
[SSH](design/previews/rune-dark-ssh-session-hover-small.png), the tooltip
also shows the full address and checkout path.
A new VM chat appears before you send its first message. Select a chat to
return to its transcript and draft. In **Settings → Remote machines**, use
**Add SSH machine…** for a host you manage or **Create VM…** under **Boat**.

### Overview

Choose **Overview** in the command palette or press **⌘J** (**Ctrl+J** on Linux)
to open [active sessions](design/previews/rune-light-conversation-overview-small.png)
across your checkouts and VMs. **Waiting for you** puts questions and approvals
first. **Unread** shows new replies above **Running** so you can catch up
without expanding **Settled**. When work is waiting or running, **Settled**
starts collapsed if it has three or more sessions.

Click the waiting count below search to jump to the next request. Click
**Unread**, **Running** or **Settled** to filter, then click again
to clear the filter. Search also finds sessions inside collapsed groups.
Use ↑/↓ to select a result and Enter to open it at your reading position.
On wide windows, the first waiting or unread session is selected automatically.
[Preview the request, reply and edits](design/previews/rune-dark-overview-unread.png)
without marking the session read. Approve or deny a command here, or use
**Open session** to answer a question. **Mark read** clears the unread flag.
Switch between **Sessions** and **Worktrees** above the list.

Press Escape to go back without changing your draft. Overview shares the
conversation sidebar and temporarily tucks away the inspector and terminal.

The sidebar footer has **Home**, **Pull requests**, **Usage**, **Chats** and
**Settings**. When a shortcut changes to **Back**, click it again to return.
**Chats** switches between chats and projects. With the sidebar hidden,
**Home** and **Pull requests** move to the titlebar.

[Thread tabs](design/previews/rune-dark-thread-tabs.png) use the same badges
as the sidebar. The active tab gets priority for its full session title.
Opening a second conversation in the same project groups its tabs behind
one project badge. The active title gets extra space when needed, and the
remaining conversations share the available width equally.
Other projects show just their badge, name and activity. Click a project to
return to its last active open thread, or click the current badge to fold or
unfold its tabs.
Right-click a project badge or conversation tab and choose **Pin project**.
Pinned badges stay at the start of the titlebar while conversation tabs scroll.
Worktrees share their project’s pin. Closing the last tab keeps the badge;
select it to return to the project or start a draft if no conversation remains.
Right-click the badge and choose **Unpin project** to keep just the open tabs.
Chats without a project always keep their titles. Caelum restores open tabs in their
last order on restart. A ring means work is running, a solid dot marks an
unread reply and an amber dot means the agent needs your input.

Press **⌘1–9** (**Ctrl+1–9** on Linux) to select a tab by position. **Ctrl+Tab**
switches back to the previous open tab. Hold **Ctrl** after pressing **Tab**
to preview recent tabs without opening them. Press **Tab** or **Shift+Tab** to
cycle, release **Ctrl** to switch, or press **Escape** to cancel.
**⇧⌘J** (**Ctrl+Shift+J** on Linux)
jumps to the next question or approval across projects.

Pause over a tab to [preview its latest reply or activity](design/previews/rune-light-thread-preview-small.png)
with the session title, checkout, branch and provider. When labels don’t fit, the
[chevron beside **+**](design/previews/rune-dark-thread-switcher-small.png)
lists the open threads. Closing a tab keeps the session
in the sidebar. The clock beside the tabs opens **Timeline** to find a prompt
or reply without replacing your draft.

When you return, [**New since**](design/previews/rune-dark-thread-catchup.png)
marks the first reply that arrived or continued while you were away. If you
were at the end, Caelum takes you there. If you were reading earlier messages,
your place is preserved. Click **New activity** to reach the first new reply,
then **Latest** to skip to the end. The divider clears once you’ve caught up.

**Needs input** appears on a session row when its agent has a question or approval
waiting. In the open conversation, the same label appears beside the session title.
When there is no pending input, **PR #… · Changes requested** links directly to
review feedback on a branch that session worked on. Use **Back** to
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
sessions. Outside Home, the sidebar **+** uses the local project’s default provider or the
current VM. **Refresh sessions** reloads active session history and model,
effort and agent catalogues across all open
projects and their worktrees, including catalogues for drafts and busy sessions.

Right-click projects, sessions, messages, files, tabs and pull requests for themed
context menus. Actions apply to the item you clicked, including background sessions
and files. Text fields offer Undo, Redo, Cut, Copy, Paste and Select all, preserving
their selection and editing history. **⇧F10** or the Menu key opens the focused
item's menu; arrows navigate, Enter chooses, and Escape or Tab dismisses it.

### Change providers and models

Use **Provider** beside the model picker between turns to change who answers
next. The conversation, draft and attachments stay in place. On the next send,
the new provider receives recent user and assistant messages as context. Earlier
responses keep their original provider labels. Switching does not change the
default provider in Settings.

Choose the model, reasoning effort and available agent in the composer. Selecting
a session automatically loads its catalogue when missing, including after a restart.
Effort and agent controls have distinct icons and labelled popouts with readable names,
selected checkmarks and options to return to the model/provider default.
The composer shows **Local** for this computer, **SSH** with the host name,
or **VM** with the machine name. Hover for the checkout and branch. In a split,
the target follows the focused conversation. The controls share a single row
when they fit. In narrow panes, the context meter, model, effort and send
actions move together to a second row. Shortcut hints and full setting values appear
in tooltips. **Stop** sits beside **Queue** while the agent is working.
Sending creates a provider session when needed. Later selection changes apply
to the next message. Search models and star favourites in the model picker.
The anchored popover keeps its original session or Settings target while open. Unavailable
current models and saved favourites remain visible; arrow keys navigate the
windowed catalogue, including after Tab moves focus. Escape or an outside click
closes it; its footer can save the current model, effort and agent as provider defaults.
For [Codex](codex.md#composer) models that offer **Fast mode**, the footer also
lets you change and save the speed. Type `$` to pick a Codex, OpenCode or
[Antigravity](#antigravity) skill.
Hover a response or Tab to its actions to copy, fork or bookmark it.
The duration beside the agent below a completed response measures elapsed time from the
original message through completion, including thinking, tool work and retries.
Restored responses use the original prompt's timestamp; loading earlier messages
fills in the duration when that prompt is outside the current history page.

When a third consecutive step starts, the transcript groups the steps in one row:
[**1 thought · 2 reads · 3 tool calls**](design/previews/rune-dark-work-fold-live-small.png).
New calls count as soon as they start. The row shows the current action, such
as **Running cargo test --workspace**, and elapsed time when available.
If the action doesn’t fit, hover over it to read the rest.
Click anywhere on the [group row](design/previews/rune-dark-work-fold-live-hover.png)
or focus it and press Space to [see each step](design/previews/rune-light-work-fold-expanded.png),
including live output. [Failed calls and retries](design/previews/rune-dark-work-fold-failed-small.png)
stay in the same group. Interrupted calls, background commands and subagents
stay separate.

To [show every step inline](design/previews/rune-light-work-fold-off.png), turn
off **Group tool calls and thoughts** in [Settings → Appearance](design/previews/rune-dark-settings.png).
Caelum remembers this choice across local, SSH and VM conversations.

Each step shows its status and timing. Active labels use a quiet left-to-right
shimmer. The heading shows the command, filename or query. Successful commands show a tick.
[Multiline commands](design/previews/rune-dark-work-fold-exit-peaceful-small.png) show a
short invocation and elapsed time. Failed steps
show **Failed** and the exit code when available. Caelum hides diagnostics meant
for the model. Expand a step to inspect or copy its command, errors and output.
Expanded results use a flat, lightly ruled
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

Completed replies show the [time, agent and duration](design/previews/rune-light-thread-catchup-small.png)
when available. Select the duration to see how the turn spent its time.
Hover over a reply or tab to its actions to copy, fork or bookmark it.

After a turn, open a file under the reply to inspect its [recorded change](design/previews/rune-dark-turn-summary-diff.png).
Three or more files fold into one row. [**Review**](design/previews/rune-light-turn-summary-small.png)
beside the files opens all changes from the turn. Hover over the reply or tab
through its actions to reveal **Undo** when a checkpoint is available.
**Review all** expands the inspector around the selected file. On narrow windows,
even a single file opens as a page. These patches come from the turn, so later
edits in the checkout only affect **Changes**.

Choose **Add patch** to attach the snapshot to the original draft. Select line
numbers in the diff to **Add selection** instead. **Back** or Escape returns
to the same place in the conversation.

Running OpenCode background commands appear above the draft. Click the command
or focus it and press **Space** to expand a scrollable log with **Copy**,
**Refresh** and **Stop**. When several commands are running, expand the count
and choose a command. Each conversation remembers its open log. With the log
focused, use **Page Up** and **Page Down** to scroll or **Esc** to collapse
it and leave the command running. If a command finishes while its log is open,
the final output stays visible until you collapse it. Completed commands also
appear in the transcript. If OpenCode drops the command before reporting its
result, **Exit unknown** replaces the timer. The log keeps **Copy** and hides
**Stop** and **Refresh**.

The compact composer activity label shows working, thinking, responding, tools,
retry, input and stopping states, including between output events. When only
background commands are running, the sidebar shows **Waiting on commands**.
The same shimmer appears on running background commands, PR checks and update
checks. These indicators follow reduced-motion preferences.

## Drafts, queues and requests

Enter and the primary button send when idle or queue behind earlier work;
Shift+Enter inserts a newline. The editor grows naturally from 48 points as the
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
**Send now** sends the draft or a selected local message ahead of queued work.
It steers the current Codex or OpenCode turn when possible. If steering is
unavailable, Caelum interrupts the turn and starts a new one with that message.
The rest of a paused queue stays paused.
**Stop** or Escape interrupts the active turn and pauses its queue. An expanded
queue with focus, dropdowns, dialogs, mentions, focused code selections and
search surfaces consume Escape before it reaches session cancellation.

When two active sessions edit the same file in one checkout on the same
machine, the composer shows **Also editing** with a link to the other session.
Expand grouped edits to see paths and open each session. The warning clears
when either turn stops or finishes. Caelum uses successful edit tools with
explicit paths or patch headers in the current turns. Shell writes, changes
outside Caelum and providers that omit edit details can go undetected.
Reads and shared Git status alone never trigger a warning.

Failed submissions stay separate from newer typing. Recovery retries once;
**Refresh session** explicitly retries again. Approvals and question
forms belong to the requesting session, including when another session is selected.
**Allow once** and **Deny** decide the current request. When Antigravity offers
**Always allow**, it remembers the decision under its own permission settings.
Caelum automatically approves its [built-in MCP tools](api.md#mcp-in-local-sessions)
in Antigravity sessions where it supplied the server.

When Caelum recognizes an exact command in the checkout root or a read of one
named file, the card shows the rule it can remember. **Allow similar in session**
approves this request and future matches in this provider session only. Each
rule match appears in the transcript. Click the rule count in the session heading
to inspect or remove a rule, or choose **Clear rules**. Restarting Caelum clears
these session rules. Destructive, ambiguous and project-wide requests cannot
be matched by a session rule.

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

Voice notes are optional. Choose **+ → Set up voice notes…** to get
[Hex](https://github.com/anomalyco/hex#downloads). Open Hex once to set up a
local speech model. Caelum looks for `hex` in Hex.app or on your `PATH` when
you return to the window. On Linux, install `alsa-utils` for recording and playback.

Choose **Record voice note** beside **+**, allow microphone access, then choose
**Stop recording**. **Play** lets you hear the recording while you review and
edit the transcript in the prompt. **Send** or **Queue** uses the draft text;
the recording stays on this computer, even for a VM session. **Discard voice
note** removes the recording and its unedited transcript. Sending, discarding
or switching drafts deletes the temporary recording. Notes stop after five minutes.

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

Paste or drop an image, then open its thumbnail in the
[image viewer](design/previews/rune-dark-screenshot-inspector.png).
Use **Copy image** or **Expand** beside the filename. Below the image, choose
**Fit**, **1:1** (actual size), **−** or **+**. Drag to pan, or focus the image
and use the arrow keys. **Back** restores the previous layout.

Images remain image payloads when sent or queued. Prompts group text and
attachments on the right. Hover or focus a prompt to copy its original text.
Message and file context menus
provide copy, reuse and attachment actions. Up in an empty composer recalls the
last prompt; Shift+Tab cycles available OpenCode agents. The context meter shows
reported token usage and the selected model’s capacity when available. It shows
the percentage even in narrow panes at the configured warning and critical
thresholds. Compaction clears the previous reading until the next usage report.

Open the meter to see **Session cost** for completed turns recorded on this
device. **Reported** uses provider amounts in USD. **Estimated** includes local
prices or older amounts whose source was not recorded. **Partial** counts the
priced turns out of all recorded turns. **Unknown** means no price is available.
Switching models or compacting the conversation keeps that running total.

Use a `mermaid` fenced code block to show a diagram in a conversation or a
Markdown file preview. An unlabelled fence can also start with a diagram
declaration such as `flowchart LR`. Fences labelled as another language stay
code. Flowcharts, sequence, state, class and entity-relationship diagrams render
locally in the current theme. Wide or tall diagrams scale to fit the image
budget; **1:1** in the expanded viewer uses the original layout size.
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
`/usage` shows account limits for Codex, OpenCode and Antigravity.
`/sessions` searches the current project's history for the active provider
(Codex, OpenCode or Antigravity), including archived sessions. Choose a result
to load that conversation.
In an idle Codex session, `/compact` compacts the conversation and `/review`
reviews uncommitted changes or follows the instructions after the command.

### Antigravity

Choose a mode in the composer or cycle with **Shift+Tab**. Settings → Providers
sets the default for new conversations. Caelum uses the modes advertised by
`agy` (Default, Accept edits, Auto and Plan in 1.6.4). It remembers the last
confirmed mode, model and thinking level per checkout and session, and reapplies
choices still available after a restart.

Type **$** for skills. Caelum matches `agy --no-server --print /skills
--output-format json` against the checkout's ACP commands. A prompt such as
`Check this change $review` is sent as `/review Check this change`. Unknown
mentions stay in the prompt. Type **/** for commands and workflows. In a
conversation with history, `/compact` runs through `session/prompt` when
advertised. It can finish without an assistant message.

Open a subagent task to inspect its type, role, prompt, status and any reported
output. In `agy` 1.6.4, `invoke_subagent` can finish with the answer only in
the parent conversation. A tool-call ID identifies the launch, not a child
conversation. Child history needs a separate session ID from the provider.

After restarting, Caelum can [reload saved history](opencode.md#antigravity-recovery)
and send a new turn. Use `/checkpoints` to review and restore local Git files.
Restoring files leaves the Antigravity conversation intact.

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

Open **Usage** from the sidebar footer, `/stats` or **Statistics** in the command
palette. Choose **Tokens** or **Cost** to filter by date, project and provider,
including Boat. OpenCode server history takes precedence over
locally observed OpenCode turns. Other providers and offline OpenCode use
completed turns observed by Caelum. Observed time is summed turn duration;
concurrent turns can overlap. Native and managed VM turns belong to their Boat
checkout. Activity dates are UTC. Hover the curve or use the arrow keys in the
chart to inspect a day. Switch **Breakdown** between **Model** and **Day**.
Older servers that only report daily steps show a steps curve.
Locally recorded OpenCode prompts count each completed step. Older records and
turns without step events count as one step per prompt. Hover a model name
to see its recorded ID.

Turn measurements live in `usage-v1.sqlite3` beside `branches.sqlite3`, with no
prompts or replies. When a provider omits token usage, Caelum approximates one
token per four visible message bytes. Costs use reported USD when available,
otherwise a known model’s standard API rates; they are not subscription charges.
Unpriced turns are marked and excluded from cost totals. Cost by type allocates
each model’s total using its relative API rates. Costs without known rates are
unattributed.

**Limits** shows the remaining allowance and reset time for each provider
window. A notch marks how much would remain at an even pace.

### Optional Resonance export

To send new, measured turns from the desktop, create `~/.caelum/resonance.json`
with a map of project paths to registered aliases and restart Caelum:

```json
{"/Users/example/Projects/demo": "demo"}
```

The primary Git checkout also covers linked worktrees. An exact entry takes
precedence; set it to `""` to exclude a worktree. Aliases are 1–64 lowercase
letters, digits, underscores or hyphens, starting with a letter or digit.
Store `client-id:client-secret` as a generic password for `ingest.caelurium.dev`,
account `caelum`, in macOS Keychain or the unlocked Linux Secret Service
(`service` and `account` attributes). Remove the file and restart to disable.

For each newly stored turn with a known outcome and reported usage, Caelum
sends a `model` span to `https://ingest.caelurium.dev/v1/traces`: alias, hashed
identifiers, timing, outcome, token totals and fully reported USD cost when
available. PR-check sessions and turns on a session's recorded PR branch
include the PR number. On a cache miss, the exporter uses the local GitHub
CLI to find a unique same-repository PR on that branch active during the
turn, including one already merged. Branch names, paths, model names, prompts,
replies and estimated usage are never sent to Resonance.
The background worker retries once. Pending exports are best-effort and may
be lost on shutdown or when the 64-turn queue fills. History is not backfilled.

Each opted-in trace POST carries one `X-Resonance-Health` header (compact
ASCII JSON, at most 512 bytes). It reports exporter-wide numbers only, with
no identifiers or content. There are no separate health requests. `v` is 1;
`at_ms` and `since_ms` are Unix milliseconds at reporting and at the start
of the window. The window starts at exporter startup or the report time
of the last acknowledged request. Failures carry forward through retries;
activity during delivery goes into the next snapshot.

- `depth` counts waiting records, excluding the current upload. `bytes` is
  the current protobuf body length.
- `errors` counts failed attempts, including credential failures. `dropped`
  counts records discarded on credential lookup failure, retry exhaustion
  or queue rejection. Excluded projects do not count. The worker resolves
  rejected worktree paths locally; if the bounded list (64 distinct paths)
  fills and another path arrives, or contention prevents tracking it, the
  report omits `dropped` for that window.
- `samples` and `p95_us` give the count and nearest-rank 95th percentile
  of up to 256 recent enqueue timings in whole microseconds, including
  rejections. These measure local submission on the usage writer, before
  worktree discovery and delivery. Sampling skips contention; both fields
  are absent when no timing was captured.

#### Single-project execution pilot

With a v3-capable collector, add `execution_project` to the same
`~/.caelum/resonance.json` and restart Caelum:

```json
{
  "/Users/example/Projects/demo": "demo",
  "/Users/example/Projects/another": "another",
  "execution_project": "demo"
}
```

This optional setting selects **one already registered alias**. Remove it
and restart to return to v1. Missing, invalid or unmapped selectors leave
the pilot off. Exact worktree exclusions still win. Only the selected alias
gets v3 on the existing authenticated trace POST. The health header, turn
IDs, billing totals and retry policy are unchanged.

- The same `model` span can include fresh input, cache reads and cache writes,
  and separately text output and reasoning. Each group sums to its original
  total. A group is omitted if any contributing usage report lacks a required
  bucket or the split is inconsistent. Explicit zeroes are preserved.
- For live OpenCode turns, `requests`, `tool_calls` and `compactions` count
  observed step starts, tool calls and compaction starts, even beyond the
  timing cap. Missing counts mean no start was observed, not a measured zero.
  A request measures a provider step, not individual HTTP attempts. Its
  first-token delay requires a matching first-token event. Tool time runs
  from call to success or failure, not from argument generation. A background
  launch measures the call, not the subsequent child lifetime. Only the tool
  category, call outcome and explicit background/foreground flag are eligible;
  no tool names, arguments, results, message IDs or child IDs are sent.
- Up to 256 matched intervals share the span as `request` and `tool` events.
  Provider timestamps have millisecond resolution. Missing, reversed or
  out-of-turn intervals are omitted. Overlap is possible. Each pending map
  holds at most 256 IDs of at most 256 bytes. Missing start-time configuration
  or cached worktree roots, incomplete streams and disconnects can leave gaps.
  The worker verifies the alias independently before export.

Timing evidence is in memory only. There is no polling, history read, extra
request, durable replay or reconstruction of missed events. Other providers
can contribute reported token splits but no execution intervals. The pilot
does not infer request outcomes, timeouts, cancellations, mode from elapsed
time, child completion, repeated operations or edit-to-check relationships.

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
pull request in the main review screen.

In a General chat, click a local `file://` link to preview the file in **Files**.
Markdown opens rendered; a line link such as `#L10` opens the source at that line.
Following a relative link replaces the preview. Switching chats closes it.

In the [file tree](design/previews/rune-dark-files-tree.png), use ←/→ to close
and open folders. The open file stays highlighted until you choose another.
Hover over a shortened name for its full path. A dot marks folded folders with
Git changes. Switch between **Paths** and **Text** in the search field.
Directories and results are paged.

Drag the handle above the preview to resize it or double-click to reset.
With one file open, its name and close button sit beside the preview actions.
Open another file to see tabs. The selected tab shows a close button; other
tabs reveal theirs on hover or keyboard focus.
When names repeat or space runs short, the **Open files** chevron lists files
with their parent folders. Arrow keys switch tabs; Tab reaches the focused tab's
close button, and closing it returns focus to a remaining tab. Tabs, folders and
reading positions persist. Native checkout watches,
provider/tool events, **Refresh** and foreground activation reload files and Changes
while preserving position. Repeated edits and staging coalesce; an edit during an
in-flight refresh schedules another read. Linked-worktree Git metadata is watched too.

Open an [image in Files](design/previews/rune-dark-files-image.png) to see it
fitted below the tree. Use **1:1** to inspect pixels, drag to pan, or choose
**Expand** to use the full window. **Back** returns to the same tab.
**Add to prompt** attaches the original image, even when the preview is zoomed.

Source previews are read-only with syntax highlighting, virtualized lines and
**⌘F** search. Markdown and SVG files also offer a rendered preview. Switch to source
to select lines, then choose **Add selection** (**+** in a narrow preview) to
attach them to the prompt. Files, local staged/unstaged/untracked
changes and continuous PR review share the same native code/diff surfaces.

Expand a project in the project switcher to see its worktrees, or search by branch.
Selecting a worktree restores its session, draft and reading position. In the
worktree manager, **Merged**, **Closed** and **Idle** identify worktrees whose
pull request has finished or which have been clean and idle beyond the configured threshold.
Use the **…** menu on a worktree row or right-click a worktree in the picker,
manager or new-session launcher. You can copy the path, open a split, rename a
managed worktree or choose **Delete worktree** to remove the checkout.
If Git finds local changes, untracked files or ignored files, Caelum shows the
checkout path, branch (or detached HEAD) and affected paths without file contents.
Review the list, including files inside ignored directories, then choose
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
immediately before deletion. The manager reports removed and skipped worktrees.
Caelum only prunes checkouts it created and still owns for the project, including
those in custom storage locations.

**If you already use weekly cleanup**, it stays enabled, but both weekly cleanup
and **Prune merged** now keep worktrees with ignored files by default. This
includes build output, `.env` files and files ignored by global Git rules. If
Caelum cannot verify the checkout or inspect its files, it skips the worktree.
For a one-time removal, use **Delete worktree** and review the paths above.

To allow disposable build output, run this in the repository and choose
**Refresh worktrees**:

```sh
git config --local --add caelum.disposablePath 'target/debug/'
```

Each value is a literal path relative to the worktree root. A trailing `/`
approves **everything ignored under that directory**; omit it to approve a
single file. Repeat `--add` for more paths. Only the repository's local Git
config applies, across its worktrees. For example, `target/debug/` allows
`target/debug/app` but a sibling `target/dev.db` still blocks cleanup. Remove
all approvals with `git config --local --unset-all caelum.disposablePath`.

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

## Monitors

Press **⌘⇧M** (**Ctrl+Shift+M** on Linux) to show or hide the bottom dock.
Use **⌘⇧[** and **⌘⇧]** (**Ctrl+Shift+[** and **Ctrl+Shift+]** on Linux)
to cycle views, or click the monitor name. Search for **Toggle monitor** or
an individual monitor in the command palette. Choosing the active monitor
from the palette hides it.

- **Session** follows the focused chat. Turn speed averages reported output
  tokens over the whole turn, including tools and waits. Cost appears when
  pricing is available. The token breakdown is for the latest request.
- **Workspace** puts waiting sessions first. Click a row to switch chats or
  the counts to open Overview.
- **Delivery** shows working tree changes and the current branch’s pull
  request. Click a file for its diff or the PR to open review.
- **Performance** shows frame time, CPU and memory. Pause sampling, reset
  history or copy a snapshot from the dock.

Right-click the dock or click its name to hide individual sections or
restore defaults for that view. The dock starts hidden. Caelum remembers
the last view, visibility and section choices across launches.

## Appearance and window lifecycle

Open **Settings** at the foot of the sidebar, use **… → Settings…** in the
workspace toolbar, or press **⌘,**. In **Appearance**,
choose System, Light or Dark. The **Light theme** and **Dark theme** menus each
offer Caelum, Vercel, Linear, Catppuccin, Nord, Tokyo Night and Translucent.
Use the theme’s default accent or choose one of six colours.

Use **…** beside **Appearance** for **Copy JSON**, **Import theme JSON…** or
**Reset appearance**. Settings search can take you straight to each action.
New installations and **Reset appearance** use **Caelum** in both modes, with a
near-black canvas in dark mode and white in light mode. Choose **Vercel** for
pure black in dark mode and neutral greys in both modes.
Saved theme choices take precedence. The former **Black backgrounds** setting
migrates to Vercel. Switching to Vercel also selects its default accent.
Under **Fonts**, enter a UI or code font and choose **Apply**. Clear either
field and apply to restore its default: Inter for the interface and
conversations, system monospace for code, diffs, the terminal and short technical
labels. Bundled OpenMono supplies missing glyphs.

Settings has keyboard-navigable pages for Appearance, Providers, Remote machines,
Worktrees, Notifications and About, with compact,
page-sized panels. Switching sections resets the page's scroll position. Provider
defaults/favourites, notification visibility and sounds, worktree storage and
cleanup policy, legacy settings import and persistence retry live here.

The **Providers** heading shows where edits apply. **Local machine** means
provider defaults are shared across local projects. **Remote (SSH)** or
**Remote (VM)** shows the machine and checkout with its own defaults. To
edit local defaults from a remote session, go back, select a local session
and reopen **Settings → Providers**.

When multiple providers are available, choose **Default for new sessions** at
the top of [**Providers**](design/previews/rune-dark-provider-agents.png). Switching provider tabs lets you edit
each provider’s settings independently. Under **OpenCode**, choose a model and
reasoning effort for each subagent or select **Inherit parent model** to follow
the main session. The switch beside **Orchestrator** turns its preset on or off.

**Worktrees** sets the stale threshold (7, 14 or 30 idle days) and opts into a
weekly cleanup that removes only clean worktrees whose pull request was merged;
it never removes dirty, unpushed, locked or busy worktrees. Unread state persists and clears only when the loaded conversation
is visible and following the latest messages.

Use **About → Check for updates** to [install updates](updates.md). If Caelum
can’t update your installation directly, it offers a link to the release.

On macOS, closing the window keeps sessions running. Click the Dock icon to
reopen it or press **⌘Q** to quit. On Linux, closing the last window or pressing
**Ctrl+Q** quits. Quitting saves your drafts.

## Shortcuts

| Shortcut | Action |
| --- | --- |
| Enter / ⌘Enter | Send or queue |
| Shift+Enter | Newline |
| Escape | Dismiss the current surface, otherwise stop active work |
| ⌘O / ⌘N | Open project / new session |
| ⇧⌘N | Project/provider launcher |
| ⌘K | Open the command palette |
| ⌘L | Focus composer |
| ⌘\\ / ⇧⌘B | Toggle sidebar |
| ⌥↑ / ⌥↓ | Move the focused sidebar project up / down |
| ⌥⌘I | Toggle inspector |
| Control + backtick | Show or hide the checkout terminal |
| ⌘P | Files/search |
| ⇧⌘F | Content search |
| ⌘F | Search the session feed or the open source file, depending on focus |
| Shift+Tab | Cycle OpenCode agent in the composer |
| ⌘, | Settings |

## Saved data

State lives in `~/.caelum/workspace-v1.json`, with branch attribution in the
adjacent `branches.sqlite3`. First launch imports the native evaluation snapshot
if present, otherwise the legacy desktop workspace database. Sources are retained;
provider conversations remain with the provider. Exported `caelum.settings.v1`
JSON can be imported from Settings. See [migration details](design/rune-migration.md)
for source paths, overrides and the remaining workflow gaps.

### Workspace recovery

If Caelum can’t read the workspace, choose a dated snapshot or **Import JSON…**.
You can also open **Settings → About → Workspace recovery** to preview a copy,
export the current workspace, or recover after an accidental edit. Reconnect a
missing volume and retry, or use **Locate…** to associate a checkout with its
new folder. Offline checkouts and unavailable providers keep their session links.
You can switch unlinked drafts to an installed provider. If no valid snapshot
remains, **Start empty and keep original** lets you import a copy later.

**Restore workspace** replaces the workspace rather than merging it. Caelum
keeps the original bytes as `original-*.json` in `workspace-v1.json.recovery/`
beside the state file. These explicit originals are separate from automatic
backups: the latest save, the first save in each of the last five active
15-minute intervals, a settings-only copy and a pre-migration copy. Files are
private to your user.
Recovered queues, including unconfirmed sends, wait for you to resume them.
Check the provider before resending. Setup trust and weekly cleanup are reset;
automations stay off until the next normal launch.

Exports contain local drafts, attachments, queued prompt text, project paths,
session links and preferences. Treat them as private: prompts and attachments
may contain sensitive text. They don’t include credentials, conversation history,
provider-managed queues, automation definitions, or checkout files. Sign in to
the original provider to load linked conversations.
