# Native workspace design

The default **Caelum** theme uses a near-black canvas in dark mode and white
in light mode. A [solo conversation](previews/rune-dark-vercel-solo.png) uses a
centred reading column. The composer aligns with the edges of the conversation.
At Comfortable density, prose is 14/22 pt,
controls are 13/20 pt and metadata is 12/16 pt.

[Your messages](previews/rune-light-messages.png) fit their contents and align
with the right edge of the composer. Replies start on the left. Line breaks,
code and attachments stay together. [**Copy message**](previews/rune-dark-user-copy.png)
appears on hover or keyboard focus and copies the original Markdown.

The desktop uses bundled Inter for the interface and conversation. Code, diffs,
terminal output, branch names and timestamps use the system monospace font
with bundled OpenMono as a fallback. Rune supplies native text editing, animated
split panes, Markdown and windowed diffs. Local sessions have model, effort and
agent controls; the [remote composer](../remote-machines.md) shows its Boat or
SSH destination, provider, model and any supported reasoning effort.
Files and changes share the side inspector. Settings is a full-window page with
its own left section list, search and Back button. Worktree creation opens
inline in the manager or Overview. Session actions use row-anchored popovers.
Overview shares the [workspace sidebar](previews/rune-dark-overview-sidebar.png)
and its width, even in a [compact window](previews/rune-light-overview-sidebar-small.png).
Returning to a thread restores its layout, including the running terminal.

## Visual reference

The [annotated workspace audit](workspace-audit.md) covers approvals, short
sidebars and folded work. The [follow-up comparisons](workspace-continuity.md#implementation-comparisons)
trace a draft through project switching, active tasks and recorded review.
The [Automations audit](automations.md) compares ways to schedule a task,
review its permissions and investigate a failed run.

| Conversation | Pull request review |
| --- | --- |
| ![Single conversation and aligned draft](previews/rune-light-vercel-solo.png) | ![Full-width file review with searchable navigation](previews/rune-dark-review.png) |

| Conversation and terminal | Compact workspace |
| --- | --- |
| ![Vercel workspace with grouped edits and a background approval](previews/rune-dark-vercel-workspace.png) | ![Light workspace at 800 points with the sidebar tucked away](previews/rune-light-vercel-workspace-small.png) |

The web-client captures and the [earlier native Vercel workspace](previews/rune-dark-vercel.png)
show the previous designs. Native captures use the live views with offline data
from [`workspace.json`](workspace.json).
Screens use one pixel per point: 1512 × 950 for the laptop tab layouts,
800 × 620 for compact and crowded scenes, and 1280 × 1000 otherwise.

The [sidebar](previews/rune-light-session-feed.png) starts at 312 points wide.
It shows **All projects** above grouped sessions and marks the selected heading
with a check. Option-click a heading to fold the others, then repeat to expand
all projects.
[General](previews/rune-dark-session-feed-colours.png) uses a stepped G to
distinguish it from projects with the same initial. Sticky project headings
follow activity until you [drag a heading](previews/rune-dark-session-feed-drag-small.png)
or use the [project menu](previews/rune-light-session-feed-reorder-small.png).
Threads follow activity within each group. When a [child session](previews/rune-dark-session-feed-child-small.png)
and its parent are adjacent, the child sits just below the parent with an
indented title. While the pointer or keyboard focus is in the list, status
updates keep their position. Pinned threads stay above the groups and show
the project name, as do search results.
[Folded groups](previews/rune-light-overview-sidebar-folded-small.png) keep one
indicator beside the name, prioritizing waiting, then running, then unread
sessions. Hover reveals the counts. The total stays on the right.
Long lists fade at the edges, below the sticky heading.
[Search](previews/rune-dark-session-feed-search-small.png)
looks inside folded groups and combines words from the title, provider,
project, branch, machine and checkout path. The first available result is
highlighted. Use ↑/↓ to browse and Enter to switch in the focused pane.
[Session rows](previews/rune-dark-session-feed-details-small.png) give the current
step or last outcome the width of the title. Activity, drafts and queued messages
share the bottom line with the branch or PR. Long branch names keep both ends
visible. Status dots and spinners sit on the group guide, clear of the selected
row. Hover over the title for the provider and model.
[SSH](previews/rune-dark-ssh-session-hover-small.png) and
[VM](previews/rune-light-vm-session-sidebar-small.png) sessions show the machine
name beneath the title. Hover for the project and branch, plus the address
and checkout path on SSH.
[Session actions](previews/rune-light-session-feed-hover.png)
replace the timestamp on hover or keyboard focus, keeping the title and status
in place. Hovering a truncated title shows the full text beside the row.

The titlebar aligns with the sidebar and gives a lone
thread room for its title. If Files or Terminal would
crowd the conversation, the sidebar opens as an overlay. With the sidebar hidden,
Home and Pull requests move into the titlebar and background approvals move from
below the session list to a strip beneath the workspace.

The [terminal](previews/rune-dark-terminal-single-small.png) groups the checkout
name, tabs and shell in one rounded pane. A soft shadow separates the pane from
the [light canvas](previews/rune-light-terminal-single.png), and its bottom edge
aligns with the composer. Hover over the left edge to reveal the resize grip.
In [full-screen programs such as `btop`](previews/rune-dark-terminal-btop.png),
backgrounds fill each cell and borders meet across rows. The program's colours
also carry over to the [light workspace](previews/rune-light-terminal-btop.png).

The [inline Review action](previews/rune-light-turn-summary-small.png) sits beside
the recorded edits above the [reply details](previews/rune-dark-thread-catchup.png).
The recorded time, agent and duration stay in place as the action icons appear.
Hover over the reply or tab through its actions to reveal **Undo** when available.
Three or more files fold into one row. A file opens in the adjacent inspector,
or as a page below 1100 points. Use `[` and `]` in the diff to move between
files, or use the arrows on the compact page. While inspecting a file,
**Review all** replaces that turn’s inline **Review** and carries the selected
lines into a full-window review.
The draft accepts the original patch or selected lines even if the checkout
has changed. Closing review restores the reading position and focus.

| Recorded file | Turn review |
| --- | --- |
| ![Recorded diff beside its reply](previews/rune-dark-turn-summary-diff.png) | ![Compact review of all edited files](previews/rune-light-turn-summary-review-small.png) |

Three or more consecutive steps share a disclosure. Thoughts, reads and other
tool calls count when they start. The row names the latest active step and
shows elapsed time when available. Once the work finishes, the time covers
the entire group. A guide connects expanded steps. Failures stay visible
outside the group. Turn off **Group tool calls and thoughts** in
**Settings → Appearance** to see individual rows.

[Hovering over a group](previews/rune-dark-work-fold-live-hover.png) highlights
only its chevron and step counts. Individual steps highlight their icon and
chevron. The full row is clickable and gets an outline on keyboard focus.

| While a command runs | Expanded steps |
| --- | --- |
| ![A running test counted in the group](previews/rune-dark-work-fold-live-small.png) | ![Individual steps and the inline patch](previews/rune-light-work-fold-expanded.png) |

[Thread tabs](previews/rune-dark-thread-tabs.png) match the sidebar badges.
The active title gets space first. Inactive tabs use the project name unless
several open threads share that project. Those threads and **General** chats
keep their session titles. Shortened titles prefer whole words. Tabs scroll
when they no longer fit. Clicking a project tab selects it immediately and
expands the active title when the pointer leaves the strip. Closing tabs
holds the next close button under the pointer until it leaves the strip.
Open tabs keep their order across launches.

A [delayed preview](previews/rune-light-thread-preview.png) shows the session
title above the checkout, branch and provider, followed by live activity or the
latest reply. When labels shorten, a chevron next to **+** lists open threads
by title, checkout, branch and provider, with project badges and shortcuts.
Hollow rings indicate running work, solid dots mark unread replies and amber
dots mark requests. ⌘1–9 selects a tab, ⌃Tab returns to the previous open
thread and ⇧⌘J jumps to the next question or approval. Switching with ⌘1–9
or ⌃Tab resumes the selected editor or question unless you’re navigating
the tabs with the keyboard.
SSH threads include the host and folder. The clock opens the selected
thread’s timeline. Files uses the same switcher for
crowded tabs or duplicate names, with parent folders below the filenames.
Long filenames shorten in the middle, keeping the start and extension together.

When you return to a thread, **New since** marks the first reply that changed
while you were away. If you were reading earlier messages, **New activity**
takes you to the divider. **Latest** skips to the end.

| Returning to a conversation | Compact window |
| --- | --- |
| ![First new reply with seven tabs](previews/rune-dark-thread-catchup.png) | ![New reply and recorded changes](previews/rune-light-thread-catchup-small.png) |

The leaf beside the clock changes from [outlined](previews/rune-dark-work-fold-exit-small.png)
to [filled](previews/rune-dark-work-fold-exit-peaceful-small.png) when **Peaceful mode**
is on. It hides routine tool calls and reasoning but keeps failed commands visible.
Failed scripts show a short invocation, exit code and elapsed time in one row.
Expand the row for the full command and output.

| Open threads | Open files |
| --- | --- |
| ![Thread switcher with project and provider names](previews/rune-dark-thread-switcher-small.png) | ![File switcher with the full filename and parent directory](previews/rune-light-file-switcher-small.png) |

In **Files**, each folder’s children line up under its name. The guides stop at
the last child. Git status lines up on the right, with a dot for a collapsed
folder containing changes. In a [narrow inspector](previews/rune-light-files-browse-small.png),
indentation stops growing after six levels. Hover over a row for the full path.

The open file stays highlighted as you move the keyboard cursor. Use ←/→ to
close and open folders, type to jump to a name, and press Enter to open a file.
One file shares a toolbar with its preview actions. Opening a second file adds
a tab strip. Drag the handle above the preview to resize it or double-click to reset.

[Images](previews/rune-dark-files-image.png) fit below the tabs. Copy and Expand
sit beside Refresh, with zoom controls below the image even in a
[narrow window](previews/rune-light-files-image-small.png). SVG files also
offer a source view. Local image links can point outside the checkout.
On macOS, Files previews the first page of PDFs up to 10 MiB. UTF-16 text
with a byte-order mark opens as text. Other binary files show up to the
first 1,024 bytes in hexadecimal. PDF pages and hex previews are read-only
and cannot be added to a prompt as the original file.

Press ⌘P to search **Paths** or ⇧⌘F to find **Text** in this checkout.
Use ↑/↓ to choose a result and Enter to open it at the matching line.
Escape clears the search and reveals the file in the tree.

**Add to prompt** (**+** in a narrow preview) sends a snapshot of the file or
selection to the focused conversation. In a split, opening a file link keeps
both panes in place.
On Home, Files follows the draft’s chosen checkout, including over SSH.

| Project files | Search inside files |
| --- | --- |
| ![Nested folders, a modified file and the selected main.rs](previews/rune-dark-files-tree.png) | ![Compact text search with highlighted matches and line numbers](previews/rune-light-files-search-small.png) |

The command palette (⌘K) puts recent sessions just below **New session**,
**New session in…** and **New general chat**. Type to search the full
session history, including archived conversations and saved
VM threads. Exact titles come first. Combine terms such as `build-box main`
to find a branch on a specific host, or type `rune #42` to narrow a
[pull request search](previews/rune-dark-command-pr.png) to one repository.
The highlight follows the result when activity changes its position. If the
result disappears, use ↑/↓ to choose another before pressing Enter.

| Command shortcuts | Find a session by machine and branch |
| --- | --- |
| ![Compact commands and shortcuts](previews/rune-dark-command-palette-small.png) | ![SSH result with the checkout path, branch and provider](previews/rune-light-command-search-small.png) |

From a conversation, press ⇧↵ on **Overview**, a session or a checkout to
open it in a split. To choose the layout first, run **Split right…** or
[**Split below…**](previews/rune-light-command-split-small.png).
**Split right…** also accepts pull requests. New splits stack vertically
below 1100 points. Use ⌥⌘ with an arrow key to focus a
pane, ⌘L to focus the composer, or `⌥⌘[` and `⌥⌘]` to rotate through the
other open panes.
The switcher and shortcuts skip parked reviews until both columns fit.
Home and managed VM conversations temporarily hide the split. Open a
project conversation to return to the other panes.

Both conversations share the composer. The highlighted title shows where
Send will go. Each conversation keeps its own draft, attachments, reading
position and `/btw` side question. Escape dismisses the focused side question
without interrupting the main turn.

| Switch between split panes | Ask a side question |
| --- | --- |
| ![Open conversations by project and branch](previews/rune-light-split-switcher-small.png) | ![Side question in the lower conversation](previews/rune-dark-split-side-question-small.png) |

On [Home](previews/rune-dark-home.png), the geometric Caelum wordmark takes
its colour from the active theme. With no projects, **Open folder…** appears
below the draft and moves into the picker beside **No project** when opened.
You can also send without choosing a folder.
Choosing a project or worktree
in the sidebar or [launcher](previews/rune-light-home-projects-small.png) (⇧⌘N)
targets the unsent draft. The composer shows the destination; choosing
**General** in the launcher clears it. With [**All projects**](previews/rune-dark-home-all-projects.png)
selected, Home keeps the same project order and folded groups as conversations.
In the project switcher, click the count to see a project’s worktrees and VMs,
or press → to expand and ← to collapse with the search field empty. A query
such as `rune fix/ navigation` finds a branch inside a folded project. The
[New session launcher](previews/rune-light-launcher-search-small.png) accepts
the same search terms.
Click [**…** beside Search](previews/rune-dark-project-switcher-menu-small.png)
to manage projects and worktrees. The pointer and arrow keys share a
[single row highlight](previews/rune-light-project-switcher-menu-small.png).

In the composer, **+** opens attachments, prompt templates and workspace actions.
The agent selector beside it shows the current provider and, when available,
its agent. Click it to switch providers or choose Build, Plan, Orchestrator or
a custom agent. ⇧Tab cycles through the current provider’s agents. The combined
model and effort control includes the context meter and sits beside the square
Send/Queue and Stop actions. These controls move together to a second row when
space is tight.
Settings opens from the sidebar footer or the toolbar’s **…** menu.
Session actions belong to the clicked row.
The archive notice sits above the composer and pauses on hover or keyboard
focus. **Archived** has its own count, disclosure and search. The trash action
on an archived session opens a confirmation naming the conversation and its
machine, even if another pane is active. Files attach through mentions, the
inspector or drops; images also support paste.
The final TypeScript tree at `82ca39d`, its regression tests and historical UI
captures are the parity reference. `388d09e` adds the follow-intent unread repair.
Shared controls now cover command panels, questions, dialogs and dropdowns, with
tool-specific icons, compact disclosure chevrons, green success indicators and
explicit loading, empty and error surfaces. Default surfaces stay neutral;
colour is carried by markers, underlines, focus borders, links and solid actions.
Active tool, reasoning, compaction, background-command, PR-check and update labels
share a restrained 2.2-second text sheen; icon-only progress uses the same effect.
Thinking uses a brain glyph. Active threads and the composer use a small matrix
drawn from the wordmark’s geometry.
Reduced motion holds the highlight still. [Failed tool calls](previews/rune-dark-work-fold-failed-small.png)
stay grouped with surrounding work. Expand the group to see each call’s status,
elapsed time and non-zero exit code on one line. Expand a step to see
its output and errors. Raw arguments and model diagnostics stay hidden. Compaction is a quiet
conversation divider with an optional expandable, copyable Markdown summary. Empty
summaries still produce a milestone, and failures survive history refreshes.
Expanded tool output sits directly on the conversation surface beside a thin rule.
Twelve-point monospace text uses twenty-point leading, wraps long tokens and stays
selectable; supported file extensions receive the shared syntax palette. A compact
copy action sits alongside the output, and single-file navigation lives in the tool
heading. Errors lead the logs with a labelled danger-coloured rule. Long output
has an independent 260-point scroll viewport and line-count footer; previews stop
at a complete line within 12,000 characters where possible. Copy retains the full
result, and full-output expansion preserves reading position.
The model popover has tabs for the providers available on the current target.
Browsing a tab leaves the draft alone until you choose a model. Search matches names,
IDs, companies, connections and context sizes; stars pin favourites at the top.
Mixed results name each connection. When all results share a connection, its
name appears once. ↑/↓ skips unavailable models. Enter chooses the highlighted
model and Escape returns to the editor. **Save as default** applies the current
model, effort and agent to new sessions. Permissions are set separately.
The effort control opens a slider with the model’s advertised levels. Click a stop,
drag the thumb or use the arrow keys to change the next message’s effort.
Inline patch previews open by
default and size to their visible file headers, code and unchanged-line gaps. Short
patches have no expansion footer; longer patches start at a 204-point viewport and
can expand to half the window height, up to 480 points. Collapsing a file reclaims
its space. The file count and tool-details action share the tool heading; filenames
stay in the diff headers. Headers use the conversation background, and selections
and hunk gaps follow the theme accent. Settings uses a left section list with
search, aligned label/control rows and page-specific heights with scrollable
overflow. Switching sections resets scrolling and dismisses the previous page's
dropdown. The **…** menu beside Appearance holds JSON export, import and
appearance reset. Settings search can focus those actions directly.
Restore defaults preserves provider credentials and worktree storage.
[Providers](previews/rune-dark-provider-agents.png) puts the new-session default
in the page header and the connection status and actions on the provider tab row.
For a missing local CLI, the setup command, **Copy** and **Refresh** appear
below the tabs.
Each OpenCode subagent’s [model and reasoning effort](previews/rune-light-provider-agents-small.png)
line up with the primary agent’s choices.
The Orchestrator switch stays in its row when the preset is off.
In Remote machines, **Add SSH machine** sits beside the list of saved hosts
and **Create VM** beside the Boat connection. Settings search can jump to a
saved host or a matching checkout. SSH details pair the host and endpoint
with harness selection and saved paths. Expand **Machine stats** to see
CPU history and memory usage. Boat machine stats show
thread status, capacity and process usage above the auto-stop controls.
Settings sections have quiet icons. About uses a theme-aware Orbit mark, a compact
version/platform line, grouped project links and a dedicated update-status panel.
Checking, current, available, newer-build and error states share the same panel;
downloads appear only for an available update, with a release-page fallback when
no matching download exists. Legacy preferences import has its own labelled row.
The transcript ends above the docked composer. Its rounded surface uses a
subtle tonal gradient and a hairline border that strengthens on focus.
A compact activity label follows session state between output events. The queue
count expands into one numbered list, with OpenCode inbox messages first and
local follow-ups next. Rows reveal actions on hover or keyboard focus. The count
and divider stay in place as messages scroll above the draft.
Slash commands, templates, custom commands and `@`/`#` choices float above the
editor in grouped sections with quiet glyphs and right-aligned hints. A single
compact bar keeps the execution target, context meter, model controls and Send
together. The [execution target](previews/rune-dark-thread-tabs.png) shows
**Local** on this computer and the machine name on SSH and VM connections.
Hover for the checkout and branch.
The target menu groups machines above branches and worktrees, with
the current checkout and **New worktree…** first in the Git section. A search
field appears when the choices exceed the available height.
The docked editor grows naturally with its draft, up to a window-aware 420-point
limit, and shrinks as text is removed. It preserves native selection and undo;
each session keeps its scroll position. The height budget reserves conversation
space above the dock. Attachment chips
wrap within the available width, with image thumbnails, a distinct remove control
and a visible Partial label. File previews fit short snapshots, with a compact
filename/path header, the Files syntax palette, original line numbers and a quiet
snapshot/Copy footer. Longer captures scroll in the code surface. Reads and
failures are named per file in the originating draft.

Images and rendered diagrams share a rounded viewer. **Copy** and **Expand**
sit beside the filename. A centred zoom bar below the canvas keeps the scale
between **−** and **+**. **Fit** follows the available space. Choose **1:1**
to inspect every pixel, including the corners. Expanding temporarily hides
the sidebar, even in compact windows.

PR review has Overview and Files changed tabs, searchable file/thread navigation,
inline feedback and a selected-feedback bar naming its destination session.
In **Files changed**, ⌘F focuses the [file filter](previews/rune-light-review-file-search-small.png).
Combine parts of a path, a previous filename or a status such as `renamed`.
Renamed files show their previous path. Use ↑/↓ to browse without moving
the diff, then Enter to jump to the file.
With the diff focused, press `n` or `p` to move between
[review threads](previews/rune-dark-review-thread-navigation-small.png)
in patch order. The toolbar counts threads in loaded files. The file list
shows up to three nearby links, including the current thread. A jump opens
resolved threads and reveals outdated or file-level comments below their file.
Switching PRs preserves each review’s tab, file filter, reading position and
pending comment. A new revision invalidates comments on the previous head.
On wide windows, choose **Split right** in review or press ⇧↵ on a pull
request in ⌘K. The conversation and [review](previews/rune-light-review-split.png)
each have an editor in their own column. **Expand review** and **Back**
keep the same diff, pending comment and conversation draft.
The [PR overview](previews/rune-dark-overview-image.png) gives the description
and discussion their own reading column. At 936 points and wider, merge actions
and checks scroll independently on the right. In a narrow pane they move above
the description. **Checks** names the first failing job even when collapsed.
Cancelled runs have a separate count and keep their link to GitHub.
The merge action and method dropdown share the theme’s primary fill.
The source viewer keeps Add to prompt / Add selection, refresh and find in its
sticky header. Changes and PR navigation put the filename before the directory.
Shared dropdowns keep field controls distinct from quiet
inline composer choices. Worktree creation provides a selected suggested branch,
searchable base and automatic location preview. The manager separates current
activity from branch, PR and cleanup information. The row’s **…** menu and
right-click menu share split, path, rename and deletion actions.
Background commands share a compact disclosure above the draft. Expand a command
to scroll, copy or refresh its output in place. The active log stays with its
conversation, including when a command finishes or the user changes split panes.
If the provider releases the command before reporting its result, show
[Exit unknown](previews/rune-light-shell-output-expired-small.png) and keep
the last output available to copy.
The sidebar shows a waiting label in the workspace accent until foreground
work resumes or the last command finishes. Prompts use a left rule and a
neutral fill. Response actions appear on hover or keyboard focus.
Usage stacks the daily chart below the provider totals at narrow widths.
Hover or use the arrow keys to inspect a day. A segmented bar shows the token
or cost mix. Switch the breakdown between models and days, or open **Limits**
to compare remaining allowances and reset times.

Timeline connects turns along a thin line. The filled dot tracks the reading
position while the row highlight follows keyboard selection. Prompts wrap above
muted reply excerpts. Local day breaks and times use recorded timestamps;
undated turns stay in sequence. Search and bookmarks open the matching message
in its original pane.

| | Historical polished reference | Native Caelum |
| --- | --- | --- |
| Dark workspace | ![Reference dark](previews/react-dark.png) | ![Native dark](previews/rune-dark.png) |
| Light inspector | ![Reference inspector](previews/react-light-inspector.png) | ![Native inspector](previews/rune-light-inspector.png) |

Overview (⌘J) opens on active sessions across projects. **Waiting for you**
puts questions and approvals first. **Unread**
keeps finished replies above **Running** and out of folded history. On wide
windows, the first waiting or unread session opens in a preview. Respond to
approvals there or [read a reply](previews/rune-dark-overview-unread.png)
alongside the prompt and edited files without marking it read.
The tabs switch between **Sessions** and **Worktrees**. The **Usage** footer shortcut
opens **Cost**, **Tokens** and **Limits** on a dedicated page.

Tabs and search stay above the scrolling list. The counts under search jump to
the next request or filter by status. While work is waiting or running,
three or more **Settled** sessions start folded. [Search](previews/rune-dark-overview-search-small.png)
reveals matches inside folded groups. Clear the field to restore the previous
disclosures. The archive button switches the tab to [Archived](previews/rune-light-overview-archive-small.png)
with its own count. Selecting a live status returns to active sessions.
Search can combine a project with a [worktree branch](previews/rune-dark-overview-worktree-search-small.png).
Use ↑/↓ in the search field to move through results, then
Enter to open the highlighted result. In a [split](previews/rune-dark-split-overview.png),
⌘J opens Overview in the focused pane or focuses the existing Overview.
The other conversation stays in view, even in a
[stacked layout](previews/rune-light-split-overview-small.png).
Open **Pull requests** from the footer and search by project and
[pull request number](previews/rune-light-overview-pr-search-small.png).
From review, Back or Escape returns to the same filter and highlighted
PR. On wide windows, press ⇧↵ to [review beside the list](previews/rune-dark-overview-review.png).
Choosing another PR updates that column. At 800 points the
[review fills the window](previews/rune-light-overview-review-small.png).

| Conversation overview | Compact overview |
| --- | --- |
| ![Questions and approvals followed by an unread reply, running work and folded history](previews/rune-dark-conversation-overview.png) | ![The same session groups in compact light mode](previews/rune-light-conversation-overview-small.png) |

| Requested PR changes · compact | Workspace menu · compact |
| --- | --- |
| ![Session title with a link to requested changes](previews/rune-dark-session-review-feedback-small.png) | ![File search and local changes in the workspace menu](previews/rune-light-workspace-menu-small.png) |

| Composer · working and queued | Composer · idle |
| --- | --- |
| ![Dark docked composer](previews/rune-dark-composer-queued.png) | ![Light docked composer](previews/rune-light-composer-empty.png) |

| Local queue · compact | Attachments · compact |
| --- | --- |
| ![Numbered local follow-ups with a pause action](previews/rune-dark-composer-queue-expanded-small.png) | ![Wrapped attachment chips](previews/rune-light-composer-attachments-small.png) |

| OpenCode queue · compact | Scrolled queue · compact |
| --- | --- |
| ![Five visible follow-ups above the draft](previews/rune-dark-composer-inbox-expanded-small.png) | ![The queue count stays visible as the hovered message reveals its remove action](previews/rune-light-composer-inbox-scrolled-small.png) |

The composer shows waiting and running subagents first. If the completed count
won’t fit, hover the heading for the full breakdown. Expand it to scroll through
active tasks three rows at a time in short panes and four in taller ones.
The queue and tasks expand independently. **Stop all** and **Inspect all**
stay in the task heading.

| Seven tabs · active subagents | Compact composer · waiting first |
| --- | --- |
| ![Seven tabs and two queued prompts with a question above six running tasks](previews/rune-dark-thread-subagents-expanded.png) | ![The waiting task, queue and full composer options at 800 points](previews/rune-light-thread-subagents-expanded-small.png) |

| Natural prompt growth | Long prompt · compact |
| --- | --- |
| ![Naturally growing docked editor](previews/rune-dark-composer-long.png) | ![Compact long-prompt editor](previews/rune-light-composer-long-small.png) |

| Attachment loading and failure | Captured text snapshot |
| --- | --- |
| ![Named attachment status](previews/rune-light-composer-attachment-status-small.png) | ![Partial snapshot preview](previews/rune-dark-composer-attachment-preview-small.png) |

| Captured text snapshot · light | Captured text snapshot · dark |
| --- | --- |
| ![Light source snapshot reader](previews/rune-light-composer-attachment-preview-small.png) | ![Dark source snapshot reader](previews/rune-dark-composer-attachment-preview-small.png) |

| Captured image snapshot | Preview and removal controls |
| --- | --- |
| ![Attached image viewer](previews/rune-light-composer-image-preview-small.png) | ![Separate attachment controls](previews/rune-dark-composer-attachments-small.png) |

| Screenshot in the inspector | Expanded screenshot · compact |
| --- | --- |
| ![Screenshot fitted to the dock with a centred zoom bar](previews/rune-dark-screenshot-inspector.png) | ![Full-width image with the zoom controls below it](previews/rune-light-screenshot-expanded-small.png) |

| Mermaid in a conversation | Mermaid in a Markdown file |
| --- | --- |
| ![Dark transcript with an inline flowchart](previews/rune-dark-mermaid.png) | ![Light Files inspector with a rendered Markdown diagram](previews/rune-light-markdown-preview.png) |

[Wide architecture flowchart in the transcript](previews/rune-dark-mermaid-architecture.png)
shows the fit-to-width view; expand the diagram to inspect its labels.

| Compact workspace | Settings |
| --- | --- |
| ![Native compact](previews/rune-dark-compact.png) | ![Native settings](previews/rune-dark-settings.png) |

| Typed tools | Continuous review |
| --- | --- |
| ![Native tools](previews/rune-dark-tools.png) | ![Native review](previews/rune-dark-review.png) |

| Compact Vercel tool output | Expanded failure output |
| --- | --- |
| ![Flat output and highlighted source](previews/rune-light-vercel-tools-small.png) | ![Error summary above command logs](previews/rune-dark-tool-error-expanded-small.png) |

| Long command output | Wrapped search results |
| --- | --- |
| ![Bounded Vercel output preview](previews/rune-dark-vercel-tool-output-long-small.png) | ![Compact search results](previews/rune-light-tool-search-small.png) |

| Active tool call | Expanded context summary |
| --- | --- |
| ![Running command with text sheen](previews/rune-dark-tool-running-small.png) | ![Compaction summary](previews/rune-light-compaction-summary.png) |

| Crowded sidebar and multiline composer | Images |
| --- | --- |
| ![Native crowded](previews/rune-dark-crowded.png) | ![Native images](previews/rune-light-images.png) |

| Caret-aware PR mentions | Selected review feedback |
| --- | --- |
| ![Native mentions](previews/rune-dark-mentions.png) | ![Selected comment and destination session](previews/rune-dark-checks.png) |

| Searchable models | Compact session actions |
| --- | --- |
| ![Native models](previews/rune-light-models-small.png) | ![Native session actions](previews/rune-dark-session-small.png) |

| Company and connection search | Compact settings catalogue |
| --- | --- |
| ![Grouped model search](previews/rune-dark-models-search-small.png) | ![Settings model picker](previews/rune-light-models-settings-small.png) |

| Saved model defaults | Saved SSH checkout in Settings |
| --- | --- |
| ![Selected model with Saved as default in the footer](previews/rune-dark-models-saved-small.png) | ![Machine, endpoint and matching path](previews/rune-light-ssh-settings-search-small.png) |

| Project/provider launcher | Background commands |
| --- | --- |
| ![Native launcher](previews/rune-light-launcher-small.png) | ![Native shells](previews/rune-dark-shells-small.png) |

| Worktree creation | Provider dropdown |
| --- | --- |
| ![Native worktree form](previews/rune-dark-worktrees-form-small.png) | ![Native dropdown](previews/rune-light-provider-dropdown-small.png) |

| Files loading | Pull request loading |
| --- | --- |
| ![Native file loading](previews/rune-light-files-loading-small.png) | ![Native PR loading](previews/rune-dark-review-loading-small.png) |

| Provider connection error | Question choices |
| --- | --- |
| ![Native provider error](previews/rune-light-provider-error.png) | ![Native questions](previews/rune-dark-questions-small.png) |

| Populated statistics | Timeline · compact |
| --- | --- |
| ![Native statistics](previews/rune-light-stats.png) | ![Current turn and local day break](previews/rune-dark-timeline-small.png) |

| Timeline · conversation drawer | Timeline · bookmarks |
| --- | --- |
| ![Wrapped prompts, reply excerpts and turn status](previews/rune-dark-vercel-timeline.png) | ![A saved prompt and a saved reply](previews/rune-light-timeline-bookmarks-small.png) |

| Compact PR workspace | In-session working indicator |
| --- | --- |
| ![Native compact review](previews/rune-light-review-small.png) | ![Native working](previews/rune-dark-working-small.png) |

| Compact token/model breakdown | Timeline search |
| --- | --- |
| ![Native statistics details](previews/rune-dark-stats-details-small.png) | ![Highlighted reply match with its prompt](previews/rune-light-timeline-search-small.png) |

| Readable PR overview | Temporary archive Undo |
| --- | --- |
| ![Native PR overview](previews/rune-light-overview.png) | ![Native archive notice](previews/rune-dark-archive-small.png) |

| User messages and attachments | Inline command output |
| --- | --- |
| ![Short and formatted messages with file and image attachments](previews/rune-light-messages.png) | ![Native command output](previews/rune-dark-shell-output-small.png) |

| Searchable worktree base | Merge method menu |
| --- | --- |
| ![Native worktree bases](previews/rune-light-worktree-base-small.png) | ![Native merge methods](previews/rune-dark-merge-method-small.png) |

| Compact composer with inline context and target | Filename tabs and attachment actions |
| --- | --- |
| ![Native narrow composer](previews/rune-dark-composer-options-small.png) | ![Native file tabs](previews/rune-light-files-tabs.png) |

| Reasoning effort slider | Provider and agent choices |
| --- | --- |
| ![Native effort choices](previews/rune-dark-composer-effort.png) | ![Native agent choices](previews/rune-light-composer-agent-small.png) |

| Home draft | Shared dock below stacked conversations |
| --- | --- |
| ![Agent and model controls on Home](previews/rune-light-home-draft-small.png) | ![Both split panes above the composer](previews/rune-dark-composer-split-small.png) |

| Session context menu | Composer editing menu |
| --- | --- |
| ![Custom session actions](previews/rune-dark-context-session.png) | ![Custom editing actions](previews/rune-light-context-editor-small.png) |

| Worktree activity | Branch search |
| --- | --- |
| ![Working and queued sessions across worktrees](previews/rune-dark-sidebar-worktrees-vercel.png) | ![Matching worktree inside its parent project](previews/rune-light-project-switcher-search-small.png) |

| Project switcher | Project-scoped worktree manager |
| --- | --- |
| ![Project initials and worktree counts](previews/rune-dark-project-switcher-small.png) | ![Compact Caelum worktree manager](previews/rune-light-worktree-manager-small.png) |

| Discard local worktree changes | Confirm the checkout path |
| --- | --- |
| ![Discard and delete in dark mode](previews/rune-dark-worktree-discard-small.png) | ![Discard and delete in light mode](previews/rune-light-worktree-discard-small.png) |

| New session: search by machine and folder | Matching checkout |
| --- | --- |
| ![Saved host found by name and path](previews/rune-dark-ssh-launcher-search-small.png) | ![Highlighted checkout with its branch and harness](previews/rune-light-ssh-launcher-match-small.png) |

| Compact file tabs | Tool icons and details |
| --- | --- |
| ![Native compact files](previews/rune-dark-files-tabs-small.png) | ![Native collapsed tools](previews/rune-dark-tools-collapsed.png) |

| Ready to merge | Review required |
| --- | --- |
| ![Native ready merge](previews/rune-light-merge-ready-small.png) | ![Native blocked merge](previews/rune-dark-merge-blocked-small.png) |

| Expanded checks | Branch update |
| --- | --- |
| ![Native check details](previews/rune-light-check-details.png) | ![Native branch behind](previews/rune-dark-merge-behind-small.png) |

| Appearance · light | Appearance · dark |
| --- | --- |
| ![Light appearance preferences](previews/rune-light-vercel-select-small.png) | ![Dark appearance preferences](previews/rune-dark-vercel-settings-small.png) |

| Remote machines | SSH checkout |
| --- | --- |
| ![Saved SSH hosts and Boat connection settings](previews/rune-light-ssh-machines-small.png) | ![Harness, checkout folder and saved checkouts on an SSH host](previews/rune-dark-ssh-machine-detail-small.png) |

| Project execution target | SSH branch and worktree choices |
| --- | --- |
| ![Choose a personal machine for a local project](previews/rune-dark-ssh-project-target-small.png) | ![Return to the laptop or create an SSH worktree](previews/rune-light-ssh-active-target-small.png) |

| Branch and worktree search | SSH folder search |
| --- | --- |
| ![Matching branches and a linked worktree](previews/rune-dark-ssh-target-search-small.png) | ![Filtering the current directory on the host](previews/rune-light-ssh-folder-search-small.png) |

| Archive a remote session | Permanent deletion |
| --- | --- |
| ![Undo with the archived session and host](previews/rune-light-ssh-archive-small.png) | ![Confirmation identifying the session, machine and provider](previews/rune-dark-ssh-delete-small.png) |

| Active SSH machine | SSH stats in Settings |
| --- | --- |
| ![Recent CPU and memory for the active host](previews/rune-light-ssh-stats-details-small.png) | ![Machine stats before opening an SSH checkout](previews/rune-light-ssh-stats-settings-small.png) |

| Boat machine stats | Appearance actions |
| --- | --- |
| ![Machine activity and auto-stop controls](previews/rune-light-remote-machine-small.png) | ![Import selected from Settings search](previews/rune-dark-settings-search-import-small.png) |

| About Caelum | Available update |
| --- | --- |
| ![Vercel About page](previews/rune-dark-vercel-about-small.png) | ![About with an update available](previews/rune-light-about-update-small.png) |

| Short inline patch | Multiple-file inline patch |
| --- | --- |
| ![Compact Vercel patch](previews/rune-dark-vercel-patch-short-small.png) | ![Light Vercel patch](previews/rune-light-vercel-patch-multi-small.png) |

| Expanded inline patch | Compact notification settings |
| --- | --- |
| ![Expanded Vercel patch](previews/rune-dark-patch-expanded.png) | ![Vercel notifications](previews/rune-light-vercel-notifications-small.png) |

| Background command count | Expanded command list |
| --- | --- |
| ![Collapsed command list](previews/rune-dark-shells-hide-small.png) | ![Background commands with elapsed times](previews/rune-light-shells-reopen-small.png) |

| One log in the command list | Output with Files open |
| --- | --- |
| ![Selected command and its latest output](previews/rune-dark-shells-inspect-small.png) | ![Inline log beside the open file tree and source preview](previews/rune-light-shell-output-files-small.png) |

| Sessions across projects | Compact sidebar |
| --- | --- |
| ![Native populated sidebar](previews/rune-light-sidebar-projects.png) | ![Native compact sidebar](previews/rune-dark-sidebar-projects-small.png) |

Each session has a title line and a second line for branch or pull request,
status and age. The project appears there only when it isn't already in the
group heading. Actions appear on hover or keyboard focus, leaving the full
title width available at rest. Closing a project retains its sessions, drafts
and running work for reopening.

[Earlier before/after comparison (`6e56970` → `9281793`)](previews/rune-refinement-comparison.png)
records the previous composer, Files inspector, merge panel and tool-header pass
using matching fixture content.

Settings offers seven theme families and six accent colours plus the theme default.
The light and dark menus each have a live preview. **Vercel** uses a pure-black
dark workspace, a white light workspace, hairline dividers and monochrome controls.
Saved choices take precedence. Existing Black backgrounds preferences migrate to Vercel.
Rune follows system reduced-motion preferences. Use the running
application to judge focus, typing, scrolling, pane motion and OS context menus;
headless replays provide deterministic interaction coverage.

## Capture and replay

Run from the repository root in the [development environment](../development.md),
or inside `nix develop`:

```sh
python3 apps/desktop/preview/capture.py
python3 apps/desktop/preview/capture.py --only vercel-solo --only vercel-workspace --only review
python3 apps/desktop/preview/capture.py --only mermaid --only markdown-preview
cargo run --locked -p caelum-desktop -- --design-fixture

cargo run --locked -p caelum-desktop -- \
  --fixtures --script apps/desktop/preview/interaction.json \
  --theme dark --scale 1 --at 9 \
  --snap apps/desktop/preview-results/rune-stream.png

# Headless: close, type into the replacement, undo, switch back, and close again.
cargo run --locked -p caelum-desktop -- \
  --design-fixture --script apps/desktop/preview/archive.json \
  --fps 120 --at 6 \
  --snap apps/desktop/preview-results/rune-archive.png \
  --tree apps/desktop/preview-results/rune-archive.json

# Native rendering/frame measurement of the initial fixture view.
cargo run --locked -p caelum-desktop -- \
  --design-fixture --native --fps 120 --frames 780 \
  --trace apps/desktop/preview-results/native.jsonl
```

Pinned Rune's `--native` mode does not dispatch `--script` events. Use the
headless commands above for scripted input and the running app for OS interaction.

The capture script writes each scene and headless pointer/keyboard replay in
light/dark and normal/compact layouts. Coverage
includes all Settings pages, models, launcher, session popovers/worktree forms, commands, shells,
Files/Changes, populated PR discussion/diffs, statistics/timeline, activity states,
loading/error/empty views, questions, images, hover and keyboard focus. The latest
fixtures include long composer options, multiple file tabs, collapsed tools,
ready/blocked/pending/conflicting/behind/draft/merged/closed PR states, Vercel
appearance, command collapse/reopen interactions and a populated four-project,
six-PR sidebar. Inline patches cover short, long and multiple-file changes in
Caelum and Vercel, plus explicit collapse and expansion replays. About includes
checking, current, available, missing-download, newer-build and error states.
Tool activity includes running and failed commands, expanded errors, wrapped search
results, long-output expansion and Vercel output surfaces. Compaction covers running,
completed, empty-summary, failed and interrupted events, plus summary expansion.
The `mermaid`, `mermaid-sequence` and `mermaid-architecture` transcript scenes
show rendered diagrams. `mermaid-fallback` keeps malformed source readable, and
`markdown-preview` shows a diagram in a file. Those captures require a visible
rendered `figure`/`img`, or the raw source block for the fallback.
PNGs, element-tree JSON and logs go to ignored `apps/desktop/preview-results/`. An optional output
directory argument is relative to the current directory. With FFmpeg installed,
replace the replay's `--at 9 --snap …` with `--video /path/to/replay.mp4 --duration auto`.
Rune's `--help` lists tooling options.

`--fixtures` supports editing/sending simulated replies, background streaming,
pane resizing and stopping. Use `--theme light` or `--theme dark` to preview
either appearance. `--evaluation-workload` adds
large histories, concurrent streams and a large PR. All fixture modes are isolated
from providers and saved data.

## Checks and measurements

Desktop interaction tests and the shared core/release checks are defined by
[contributing](../contributing.md#checks). See [native measurements](rune-evaluation.md),
[performance instructions](../performance/README.md),
[desktop development](../../apps/desktop/README.md) and [migration status](rune-migration.md).
