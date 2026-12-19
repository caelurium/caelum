# Remote machines

- **Already have an SSH host?** [Use your own machine](#use-your-own-ssh-machine)
  to run Codex or OpenCode. You don’t need a Boat account.
- **Need a VM?** [Create or attach a Boat checkout](#create-or-attach-a-checkout)
  for Codex, [OpenCode](#prepare-an-opencode-runner) or a Boat-managed Pi conversation.
  The VM has its own Git checkout and disk.

## Create or attach a checkout

1. Connect GitHub and agent credentials in your
   [Boat account](https://docs.boat.dev/integrated-agents/keys.md). In Caelum,
   open **Settings → Remote machines**, click **Sign in with Boat**, and
   approve access in your browser. Allow account and sandbox read access
   to list machines. You can also enter a Boat API key instead. Once the
   account is verified and saved, Caelum requests focus and shows a green
   dot beside **Connected** and your account name when available. Choose
   **Change…** to sign in with another account or replace the key.
2. Click **Create VM…** in **Settings → Remote machines** or **New session**.
   Use the current project, choose another, or open a project folder with a GitHub `origin`.
3. Choose **Codex**, **Pi** or **OpenCode** (when available), the [machine size](https://docs.boat.dev/machines.md)
   and auto-stop, then click **Create VM**. Creation prepares the checkout;
   your first **Send** starts the conversation. For OpenCode, follow the
   runner setup below before sending. For managed agents, configure credentials
   in [Boat → Agents & Proxying](https://boat.dev/dashboard?tab=agents).
   Caelum uses an existing published feature branch. If the branch only exists
   locally, Caelum creates the same branch name on GitHub at the published tip of
   `origin/main`. From `main` or detached HEAD, it creates `caelum/<session-id>`
   from that tip instead. Creating a branch uses your laptop’s authenticated
   `gh` and requires permission to create refs on the repository.
   Caelum verifies the ref before asking Boat to allocate the VM.
   It uses a matching single-repo
   environment or creates a dedicated one. Unpublished commits, staged changes
   and files on your laptop stay there.

![Create VM with the branch to publish and selected machine size](design/previews/rune-light-remote-create-ready-small.png)

To attach instead, right-click a project, choose **Open on remote machine…**,
and choose the machine under **Existing VM**. It must have a
current single-repo environment for the project's GitHub origin. **Resume** a
stopped machine to use its saved disk; attaching keeps its current branch.
If setup fails, **Refresh checkout** retries that checkout on the same machine.

If setup reports a missing checkout, look on the VM itself. Replace `VM_ID`
with the Boat ID shown for that machine:

```sh
boat exec VM_ID 'pwd -P; find "$HOME" -maxdepth 3 -name .git -prune -print'
```

Boat normally clones into `$HOME/<repository>`. Caelum checks the VM command
workdir and home for a Git checkout with the selected `origin`, so the folder
need not have the repository’s name. If it lives elsewhere, a link from an
unused `$HOME/<repository>` to the checkout also works.
On a newly created VM Caelum can clone a missing repository using the VM’s
GitHub access. When attaching to an existing VM, restore the missing checkout
first, then click **Refresh checkout**. If it was previously verified, restore
it at its saved path so the same sessions and files are reopened.

## Prepare an OpenCode runner

Choose **OpenCode** in **Create VM** to prepare a machine for OpenCode.
After Boat prepares the checkout, Caelum connects with pinned-host-key SSH
and checks the running service. It verifies the service PID and version, reads
the session list, and checks the API for child sessions, permissions, moves,
prompts, history and events. Setup does not send a model prompt.

If no service is running, Caelum uses OpenCode **2.4.2** or installs the
checksum-verified Linux x64 or arm64 release at
`~/.local/lib/caelum/opencode/2.4.2/opencode` and starts its background
service. The Rust core coordinates the installation, reads the service
registration over SFTP and probes the API through the SSH tunnel. The release
downloads directly to the VM. The bundled Boat CLI stays in place. Reopening the runner verifies
the service again without downloading a compatible installation.

If setup reports an incompatible live service, finish any active turns and
stop that service on the VM, then choose **Refresh checkout**. This retries
on the same machine. A ready runner confirms API compatibility; provider
credentials and model access are configured on the VM.

### Sign in to ChatGPT on the VM

The VM's OpenCode service owns its ChatGPT credential. Caelum does not copy
your laptop's OpenCode login to the VM. After the runner is ready, choose
**Sign in on VM…** in its setup card. You can also use **ChatGPT sign-in on
VM** from a VM session's **…** menu, the VM row's context menu, the command
palette, or **Settings → Providers → OpenCode** while that VM is selected.

Caelum asks the VM's OpenCode service for a device sign-in, then shows a
one-time code and the ChatGPT sign-in page. Open that page on your computer,
enter the code there, and leave Caelum open while it waits. On success the
new credential is active in the VM's OpenCode service and Caelum refreshes
the VM's model catalogue. **Cancel** stops waiting; the code expires on its
own. A failed or expired attempt can be retried from the same surface.

This is separate from your laptop's provider login. Signing in on the VM does
not sign this computer in or out, and signing in locally does not change the
VM. To reconnect an existing runner, use the same action even if its old
credential still appears active. This is useful when an earlier credential
was copied from another machine or is rejected by OpenAI. You do not need to
sign out on this computer or remove the VM's old credential first. Starting a
new sign-in does not delete the VM's previous credentials; OpenCode activates
the newly created one. If the VM's OpenCode service restarts before the
attempt finishes, start a new sign-in because the old attempt no longer
exists.

![ChatGPT device sign-in waiting for its one-time code on a VM](design/previews/rune-dark-remote-login-small.png)

When the checkout says **OpenCode runner ready**, Caelum opens an OpenCode
session directly on the remote checkout (and selecting the VM from the sidebar
or **New session** opens straight into that OpenCode lane). Choose **Remote VM…**
in the composer’s execution target menu to hand off a local conversation.

![Ready Boat runner with sign-in and Open OpenCode session actions](design/previews/rune-dark-remote-runner-small.png)

You can disconnect while the VM is running and return to the same session;
Caelum reconciles existing history and pending input. **Stop machine** stops
the VM. While Caelum is connected, active turns renew the checkout's auto-stop
timer; detaching does not extend it.

## Open a VM session

Click a VM in the sidebar to return to its session. From a conversation, open
**New session** (**⇧⌘N**) and find the VM under its project. Click the machine
name to start the provider shown beneath it (Codex or OpenCode), or click
**Pi** for a managed conversation. You can search
by machine name, repository or branch. **⌘N** in a VM session
starts another draft on that checkout. Select any local or VM row in **Sessions**
to switch back, even while another session streams.
For native Codex, the normal session list, model and effort pickers, transcript, questions
and approvals use Codex on the VM.
**Files** and **Changes** read that checkout. Opening or switching
sessions does not submit a message.

![A VM session open in the same window as local sessions](design/previews/rune-dark-native-connected-small.png)

![New session with a Codex VM destination listed under its project](design/previews/rune-dark-vm-session-launcher-small.png)

Allow the [`ssh` action](https://docs.boat.dev/ssh-access) for native sessions.
No Caelum installation is needed on the VM. Caelum verifies its SSH host key,
Git root and origin, then forwards a loopback port to the VM’s Codex WebSocket
`app-server`. The installed `codex` must support `app-server --listen ws://…`
(Codex CLI `0.171.0` does). Caelum starts the server if needed. It uses the VM’s
Codex settings and credentials. Drafts and session settings are kept
on this computer, scoped to their account, machine and repository. **Save as
default** sets the model, effort and agent for new Codex sessions on that
checkout. Permissions are configured separately.
Earlier VM sessions, favourites and drafts are preserved. If you open a saved
native OpenCode session, its ID, settings and draft stay with that session.
Its provider history stays on the VM. **New Codex session** opens a separate
draft on the same VM.

If Codex reports `workspace routing discovery unauthorized (401)` on a Boat
VM, reconnect ChatGPT in [Agents & Proxying](https://boat.dev/dashboard?tab=agents).
Once other work on the VM finishes, stop and resume it to reload credentials,
then retry the prompt. The VM uses its own sign-in even in an empty workspace.
Adding a GitHub project or signing in again on your laptop won't refresh it.

If SSH drops, you can keep editing. Caelum tries to reconnect once; if the VM
has stopped, **Resume** it from machine stats and reconnect in the same session.
The connection verifies the new host key, reloads history and
restores questions and approvals that the provider still has pending. Check the transcript before retrying
a message marked unconfirmed. Closing the window detaches; it does not stop
the VM. Active native Codex turns extend Boat’s auto-stop timer using the
checkout’s saved lifetime. Closing Caelum or leaving a VM idle lets that timer
expire.

![A disconnected Codex VM session with its unsent draft still visible](design/previews/rune-light-native-offline-small.png)

## Use your own SSH machine

Caelum creates Git checkouts under `~/.caelum/checkouts` in the SSH account’s
home directory. You can also open an existing repository elsewhere on the host.
Codex or OpenCode runs there; Caelum keeps the editor, drafts and session links
on this computer. No Boat account, local clone or GitHub origin is required.

### Before you connect

- Use an alias from `~/.ssh/config` or a `[user@]host` address. IPv6 addresses
  work with or without brackets, for example `dev@[fd7a:115c:a1e0::1]`.
  Enter the port separately. Caelum uses your existing SSH configuration,
  `known_hosts`, key and agent.
- Trust the host key first. Caelum verifies it with strict host checking and
  never accepts an unknown key or replaces a changed one. Run the `ssh` command
  shown in the error in Terminal, compare the host key fingerprint with the
  machine owner, and fix the `known_hosts` entry yourself before retrying.
- Install Git and either Codex or [OpenCode v2](https://opencode.ai/docs/) on
  the host. Sign in to your provider there as the SSH user. Caelum uses that
  account’s credentials. The provider need not be installed on this computer.
- Use ordinary LAN or SSH reachability. A Tailscale address works when your SSH
  configuration and key already do; Caelum has no Tailscale account integration.

### OpenCode on a personal machine

Choose **OpenCode** in the remote checkout. Caelum reuses the SSH user’s
background service or runs `opencode service start` if it’s stopped. You can
close the terminal. A standalone `opencode serve` doesn’t register a shared
service and isn’t needed.

If Caelum asks for v2, run `opencode --version` on the host. Caelum looks on
the non-interactive SSH `PATH` and in common install locations, including
`~/.opencode/bin` and Homebrew. After installing v2, click **Retry** in the
conversation. If a running service fails verification, run
`opencode service status` on the host. Caelum leaves that service running.

### Add a machine

1. Open **Settings → Remote machines**. SSH machines are stored locally and stay
   listed while signed out, offline or without a project open.
2. Click **Add SSH machine…**.
3. Enter a name, the host or SSH alias and an optional port, then click
   **Save machine**. This only saves the endpoint; Caelum does not connect.

### Check machine stats

In **Overview**, expand **Activity & usage**. **Machines** shows your laptop
and each saved SSH host once, even if it has several checkouts. Click a host
to see its CPU percentage, recent CPU history and memory used out of total.
You can also select the host in **Settings → Remote machines** and click
**Machine stats**, or choose **Machine stats…** from its composer menu.
Collapse **Machine stats** in Settings to stop sampling there. The checkout
path and harness selection stay in place.

| Overview | Active SSH machine |
| --- | --- |
| ![Laptop and SSH host usage side by side in Machines](design/previews/rune-dark-ssh-stats-overview.png) | ![CPU history, memory usage and checkout on the active host](design/previews/rune-light-ssh-stats-details-small.png) |

Caelum samples visible Linux and macOS hosts over SSH every five seconds.
You can check usage before opening a checkout or installing a provider. If
stats are unavailable, hover over the status for the SSH error, then use
**Retry machine stats** on the host or refresh Overview.
In a split, the composer’s **Machine stats…** follows the focused pane.
Check the path, branch, harness and SSH status there. If the connection
drops, click **Reconnect** beside the status to retry that checkout.

### Switch a project between your laptop and a host

In a project conversation or on **Home** with a Git project selected, click
**Local** in the composer. Choose the SSH machine to open the matching
checkout in that pane. Click the machine name and choose
**Local machine** to return to the exact worktree you started from. If that
worktree is closed or unavailable, **Local machine** opens **General**.

| Choose a machine | Work on the host |
| --- | --- |
| ![Local project with a saved SSH target](design/previews/rune-dark-ssh-project-target-small.png) | ![SSH target with the original local worktree and remote Git actions](design/previews/rune-light-ssh-active-target-small.png) |

On first use, **Clone repo** runs Git on the host using the project’s SSH or
HTTPS `origin` and the host’s own credentials. Caelum checks out the exact local
branch and commit, even if the remote branch has moved. Each local worktree
gets its own folder under `~/.caelum/checkouts`. Click **Opening…** to cancel.

If the host can’t fetch that commit, or there’s no usable `origin`, Caelum
copies the committed `HEAD` and its history over SSH, including unpublished
commits. This fallback requires a complete local history. Staged, unstaged and
untracked changes stay on the laptop.

Later switches reuse that checkout with its own edits and commits. The two
copies don’t sync. If the managed checkout is missing, reconnecting prepares it
again. Selecting `~/.caelum/checkouts` itself opens the project’s folder inside it.

Switching machines keeps the same conversation, draft, attachments and supported
provider in the current pane. Your next message starts a provider thread on the
chosen machine with recent conversation context. Other chats on that machine
keep their own drafts.

Choose **Codex** or **OpenCode** in the composer. Files, Terminal and Git use
the selected host and checkout. In the machine menu, look under **Branches &
worktrees** to switch branches or choose **New worktree…**. Long lists have
[search](design/previews/rune-dark-ssh-target-search-small.png). If another
worktree already has the branch checked out, Caelum opens it instead.
New worktrees live under
`~/.caelum/worktrees/ssh-<key>` on the host.

![Creating a linked worktree on an SSH machine](design/previews/rune-dark-ssh-new-worktree-small.png)

### Open a folder on the host

Select the machine in **Settings → Remote machines** or from the execution
target menu on **Home** with no project selected. Choose **Codex** or
**OpenCode**.

- Paste an SSH or HTTPS Git URL into **Folder or Git URL** and click
  [**Clone repository**](design/previews/rune-light-ssh-clone-small.png).
  Git uses the host’s credentials and the repository’s default branch.
  Pasting the same URL again reopens the checkout.
- Click **Browse…** and select an existing repository, or enter an absolute
  top-level path such as `/srv/project` and click **Open checkout**.
- Leave the field empty and click **Create checkout** to initialize or reopen
  `~/.caelum/checkouts/workspace`.

In [Browse](design/previews/rune-light-ssh-folder-search-small.png), filter a
long directory listing by typing part of a folder name. Filtering uses the
current listing. Use ↑/↓ and Enter to enter a folder, **Parent folder** to go
up, or Escape to close the browser. Click **Open checkout** when the path is right.

To use another folder for a project, select the active machine again in the
execution target menu. Pick a saved checkout or browse to another repository.
The project will reopen that folder next time. **Machine stats…** includes
**Copy checkout path** for the full remote path.

Search [Settings](design/previews/rune-light-ssh-settings-search-small.png)
or [New session](design/previews/rune-dark-ssh-launcher-search-small.png)
by host, address, provider, path or branch. For example,
`build-box /srv` finds saved folders on `build-box` without connecting. If just
one folder matches, selecting the host [highlights that checkout](design/previews/rune-light-ssh-launcher-match-small.png)
and shows its branch when known. Press Enter again or click the row to reopen
the session and draft. The checkout uses its remembered provider unless you
select a different harness.

Editing the name or endpoint keeps the saved checkout IDs, so sessions and
drafts continue to open at the same paths. Changing the endpoint does not move
anything on either machine.

### Forget a machine

Open the machine and click **Forget…**, then confirm. Caelum removes the saved
endpoint, its checkout paths, and the drafts and session links for those
checkouts on this computer. The host’s files, Git history, provider sessions and
credentials are untouched, and Caelum sends no remote command.

## Delete a remote session

For a Codex or OpenCode session on a personal SSH machine or Boat VM, wait for
the turn to finish and choose **Archive session** from the session menu.
The [archive notice](design/previews/rune-light-ssh-archive-small.png) names
the machine and offers **Undo**. Later, select **Show archived sessions** in
the sidebar. Search **Archived** by title, machine or checkout path. Use the
session menu to **Restore session** or the trash button to **Delete session
permanently**. The [confirmation](design/previews/rune-dark-ssh-delete-small.png)
names the session and its machine. If two saved hosts share a name, it also
shows the SSH address. Confirming removes the conversation from the remote
provider and leaves the checkout and its files in place.

## Connected, but Create VM returns 403

Connecting checks that Caelum can read the account and list VMs. Creating a VM
needs `sandbox.create` for its environment. **First-time repository setup also
needs `environment.write`** to create and configure the Boat environment.

- If Caelum reports **Create checkout environment** or **Configure checkout
  environment** and your key lacks `environment.write`, create a scoped key
  with your current permissions plus `environment.write` in [Boat → API Keys](https://boat.dev/dashboard?tab=api-keys).
  Enter it in **Settings → Remote machines → Connect Boat** for the same
  account. Reopen **one** failed checkout, or click **Refresh checkout** if it’s
  already open, to retry its original request.
- To keep a key without `environment.write`, configure an [environment in Boat](https://docs.boat.dev/environments/repositories.md)
   with just this repository, its exact clone branch, GitHub access and agent credentials enabled, and
  **Safe for third parties** off. Reopen VM setup so Caelum discovers it. The
  key still needs `environment.read` and `sandbox.create` for that environment,
  `exec` to prepare the checkout, and `ssh` to connect a native session.
  Managed Boat conversations use `agent.prompt` to send a prompt.

If the failing step is **Create VM**, check the action **and** the key’s allowed
environments, or follow the size restriction in the error. See [Boat key scopes](https://docs.boat.dev/api-keys/scopes.md).

## Continue a local session on a VM

Open the composer’s execution target menu and choose **Remote VM…**.
On Home, choose the draft or a recent session. In a conversation, the handoff
uses that composer’s session.
Finish any active local turn and queued prompts first.

For a handoff, Caelum checks the session’s exact worktree (or Home’s chosen
checkout). The dialog shows the published branch, or which branch **Create VM**
will publish from `origin/main`. Opening the dialog never creates a ref. Attaching
to an existing VM does not publish or switch its branch; it must already match.

![Handoff showing the base commit and options for a new VM](design/previews/rune-dark-remote-handoff-new-small.png)

Choose an existing VM, or choose the size and auto-stop time and click
**Create VM**. While Boat prepares the checkout, a progress card takes the
place of the message editor. The editor returns with a copy of your unsent draft.
Your original session and draft stay on the laptop.
If the VM already had a conversation, its row stays in **Sessions**.

The first time you press **Send**, Caelum includes the local user and assistant
messages as context for the selected VM harness, independent of the local
provider. Setup shows how much chat
will travel: up to the most recent 200 messages or 64 KiB of text. Tool output,
reasoning, attachments and unpublished Git work stay local.

## Existing managed Boat chats

Managed conversations from earlier builds remain in **Sessions**.
These conversations use [Boat’s integrated agent API](https://docs.boat.dev/platform-guide/agents.md)
and keep their existing Boat conversation IDs and provider settings.

**Before your first Send**, open **Boat default** in the VM composer and select the
**Codex** or **Pi** tab. Search [Boat’s model catalogue](https://docs.boat.dev/integrated-agents/harnesses-and-models.md#the-model-catalog)
and choose a model your Boat credentials support. You can change your choice
while drafting. Only **Send** starts the
conversation, using the last choice you made.

![Choosing a model with the first VM message still in the editor](design/previews/rune-dark-vm-first-model-small.png)

Each VM chat remembers its choice. Between turns you can pick another model in
the same conversation. Browsing another tab doesn’t switch the chat until you
choose a model or **Boat default**. The latter uses your Boat settings and works
even when the catalogue can’t load.

To change reasoning depth, choose a specific model, then click the effort value
beside its name. Each slider stop is a level Boat advertises for that model.
For example, you can choose **High** before the first Send, then choose a lower
level for a follow-up without leaving the conversation.

![Choosing High reasoning effort in a Codex VM draft](design/previews/rune-light-vm-first-effort-small.png)

**Reset to Boat default** lets Boat choose the level. **None**, when
listed, explicitly requests no extra reasoning. Changing model or provider
resets effort; switching away from a chat and back keeps its choice. The model
setting **Boat default** leaves both decisions to your account. Models that
list no effort levels have no effort picker.

Reopen Caelum and select the saved conversation row to continue the same thread.
If Boat may have accepted a prompt but the acknowledgement was lost, check
Boat and reconnect using the prompt ID.

When the VM is ready and its turn has finished, choose **Conversations** and
click **+** beside the machine name to start a new Boat conversation. **Sessions**
immediately selects the new chat and keeps the previous chat in the list.
Click either row to return to its draft. Both use the same VM files and branch.
Only **Send** starts the new Boat conversation.

![A new session and an existing Boat conversation on the same machine in Sessions](design/previews/rune-light-vm-session-sidebar-small.png)

To switch providers in an existing chat, finish the current turn, then click the
agent selector beside **+** and choose **Codex** or **Pi**. The next **Send** uses that provider
in the same [Boat conversation](https://docs.boat.dev/integrated-agents/conversations.md#switch-harness-or-model-in-a-conversation).
Your draft stays in the editor, and earlier replies keep their original provider labels.

![Choosing the harness for the next message in a VM chat](design/previews/rune-light-remote-provider-small.png)

### See what the agent is doing

Look in the VM transcript while a turn runs. **Working on VM…** means the turn
is active but hasn’t reported a more specific action. Three or more consecutive
steps share a row that counts each call when it starts. The row shows the
latest active step and how long Caelum has seen it running. When the group
finishes, the timer shows the total observed duration.
[Expand the row](design/previews/rune-dark-vm-work-expanded-small.png) to see live
steps, or turn off **Group tool calls and thoughts** in **Settings → Appearance**.
Failed calls stay visible.

When you return to a VM conversation, **New since** marks the first reply
that arrived or continued while you were away. If you were reading earlier
messages, **New activity** takes you to that reply. **Latest** jumps to the end.

Tool calls show their name, status and, when available, the file or executable.
Click a tool row to see its command and text result or error. An open call updates
when its result arrives. You can reopen it after restarting Caelum as long as Boat retains the
event. Older saved rows without an event reference show their summary only.

![An expanded VM tool call with its command and test output](design/previews/rune-light-vm-tool-output-small.png)

Boat’s [managed event feed](https://docs.boat.dev/api/reference/agent/list-sandbox-events.md)
publishes replies and tool calls. It doesn’t guarantee a separate thinking
stream. If a response includes a public reasoning-summary item, Caelum shows
**Thinking…** while it’s active; click the row to read the summary. A high
effort setting alone doesn’t mean a summary is available.

### Resume or manage the machine

For chats migrated from the original hosted OpenCode preview into the **Boat
composer**, the saved transcript and draft stay available for reference.
Sending from that composer starts a managed conversation. Caelum no longer
contacts the original preview service.

Find the checkout under **Remote VMs** in the project sidebar. **Stop** in the
composer interrupts just the selected turn. **Stop machine** keeps the disk
for a later resume. **Delete VM on Boat…** permanently deletes the machine and
its disk. Confirm its exact name and ID; Caelum removes the chats, drafts and
links only after Boat accepts deletion. If it fails, the checkout stays available
to retry. The key needs `sandbox.delete` or `sandbox.delete-own` for a VM it
created. A setup that has no Boat machine ID can only be discarded locally.

Click the server icon in the remote composer or the original linked session for
machine stats: capacity, the auto-stop deadline, and the busiest sampled process.
From the original session, **Open VM conversation** returns to its specific
thread. **Pin stats** keeps process activity visible in the VM composer.

The default lifetime is **1 h**. For longer work, choose **8 h**, **24 h**,
or **Until stopped**. Boat automatically moves a timed VM’s deadline forward
while a managed Boat prompt is running or waiting, even if Caelum is closed.
Standalone commands and services don’t renew it. In machine stats, choosing a
duration under **Auto-stop** resets the timer from now without interrupting
the turn. **Until stopped** keeps billing until you stop the VM; trials require
a timer of at most 2 h.
See [Boat’s auto-stop guide](https://docs.boat.dev/long-running-tasks/auto-stop.md).

For a managed Git commit or push in a Boat conversation, open **Changes** from
machine stats or **View remote changes** from the workspace menu.
Review and commit the VM's tracked and non-ignored new files; **Push
branch** publishes the reviewed commit to GitHub. In your local project, run
`git fetch origin` to bring the branch back.
