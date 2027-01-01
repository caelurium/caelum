# Security boundaries

## Project filesystem access

- Rune selects files/directories with native dialogs and submits requests to the shared Rust application layer. Core owns project reads, Git operations and provider processes.
- Treat paths from dialogs, project URLs and provider data as untrusted. `Project::open` rejects empty paths, canonicalizes selected roots, and only accepts directories.
- Filesystem operations must resolve existing paths through `Project::resolve_scoped_path`. It canonicalizes the target and rejects paths, including symlinks, that escape the selected project.
- The scoped resolver intentionally covers existing paths only. Any future file-creation API must also defend against symlink races (for example, using directory-handle-relative operations) before it is exposed.

## Provider approvals

Provider adapters submit `PermissionRequest` values that retain structured provider data. The broker publishes the display fields, request owner, a fresh attempt ID and, when available, a narrow rule description. Raw provider payloads are not forwarded to the UI.

- **Allow similar in session** is offered only for recognized exact commands in the checkout root or single-file reads. Rules match structured requests, never display strings. File changes, additional privileges and unclassifiable requests remain manual.
- Rules live in memory, scoped to the checkout, provider and conversation. Each match receives a one-shot approval and a transcript entry; the session heading supports inspection and revocation. The broker verifies the pending attempt before accepting a decision, including when a provider reuses an ID.
- Timeouts, cancellation, app shutdown, unknown IDs, and dropped waiters never grant permission. When Caelum disconnects from a detached Codex server it discards its local callbacks; Codex can replay outstanding requests on reconnection.

The Codex adapter routes app-server command-execution and file-change approval requests through this broker. Caelum responds with a one-request `accept` or `decline`; unsupported request methods are rejected instead of being silently granted. New threads default to Codex's `workspace-write` sandbox and `untrusted` approval policy. Workspace permission modes (`Ask` and `Auto (workspace)`) keep filesystem writes scoped to the workspace while enabling outbound network (`networkAccess: true`) on turns. **Auto-review with Guardian** delegates approval decisions to Codex with `approvalsReviewer: "auto_review"` and disables network access inside the sandbox. Read-only side questions remain offline (`networkAccess: false`). Review those provider-managed sandbox semantics separately from Caelum's own filesystem boundary.

The OpenCode adapter maps server `permission.asked` requests to the same broker and responds with OpenCode's one-shot `once` or `reject` decision. It never answers `always`. OpenCode applies its own project permissions and tool sandboxing; those provider-managed rules do not become Caelum filesystem restrictions.

Antigravity maps decisions to the ACP option ID for `allow_once`, `reject_once`
or, when offered, `allow_always`. Missing or ambiguous options cannot grant
permission. Antigravity controls the scope and lifetime of **Always allow**.

For a session created or loaded with Caelum's own `caelum mcp` adapter, Caelum
automatically selects `allow_always` or falls back to `allow_once` for the
adapter's known tools. This requires an `agy` `call_mcp_tool` request with a
matching structured server and tool name. Display text and command strings
cannot authorize a call. Reloading without the adapter clears this trust.

## Child-process lifecycle

Provider adapters must launch a configured executable with a discrete argument vector, never by interpolating input into a shell command. App-owned provider children are registered with `ProcessRegistry`. They can be polled for an exit status, explicitly terminated on cancellation, and killed/reaped on app shutdown or when their managed handles are dropped.

Local interactive Codex sessions use a detached app-server bound to `127.0.0.1` with capability-token authentication. Only the token digest appears in the command line. Caelum stores the token, port, PID and executable fingerprint in a private `0600` file under `~/.caelum/codex/`. Treat this file as a credential. A file lock serializes startup; Caelum checks the process identity and initializes an authenticated WebSocket before reusing it. The server has its own process group and no connection to Caelum’s standard streams. It is outside `ProcessRegistry` and can finish work after Caelum exits. Each checkout scopes thread discovery and event delivery to its own project.

The OpenCode adapter accepts only a registered loopback endpoint and verifies readiness, PID, and version through `/api/info`. When needed, Caelum starts `opencode serve --service --hostname 127.0.0.1` in a separate process group with standard streams disconnected. A file lock serializes startup across Caelum instances. OpenCode owns its private (0600) registration and optional Basic authentication password. The shared service stays outside `ProcessRegistry` and survives application shutdown.

## Personal SSH machines

**Settings → Remote machines → Add SSH machine…** stores only a display name,
an OpenSSH destination, an optional port and the checkout paths chosen for that
machine. It does not store a key, password or provider credential. The address
may be an SSH config alias or `[user@]host`. Saving or editing the endpoint
does not connect. Caelum contacts the host to read machine stats or when you
browse, create or open a checkout.

- Caelum runs the system `ssh` with the user's own configuration, identity
  files, agent and `known_hosts`. It uses strict host-key checking and does not
  add unknown hosts or accept changed host keys automatically. Authentication
  failures and host-key problems are reported with a manual diagnostic command.
- **Machine stats** requests readings for the selected host. Caelum reads
  aggregate CPU and memory every five seconds over a verified SSH connection.
  Sampling needs no repository or provider, and the short CPU history stays
  in memory. Leaving the view or putting Caelum in the background stops sampling.
- Checkout paths must be absolute and normalized. The connection verifies over
  SSH that the selected directory is the Git top-level directory before any
  provider work starts. Remote file and Git operations stay under that checkout.
- When you create a checkout from a local project, Caelum transfers the selected
  `HEAD` and its reachable Git history over the verified SSH connection.
  Working-tree changes, other branch refs and local Git configuration stay on
  this computer. Creating a checkout without a project transfers no repository.
- Codex or OpenCode must already be installed and configured on the host.
  Caelum uses the host’s provider credentials and extensions. It does not copy
  local provider credentials or install host packages.
- For OpenCode, Caelum starts the SSH user’s installed v2 service when its
  registration is missing or the registered process has exited. It reads the
  registration over SFTP, forwards only a loopback listener, and verifies the
  live PID, version and session API. An incompatible live service is never
  replaced. Disconnecting leaves the shared service running.
- Ordinary LAN and SSH reachability is used. A Tailscale address requires only
  that the user's existing SSH configuration and key work; Caelum has no
  Tailscale account or API integration.
- **Forget…** removes the saved endpoint, its checkout paths, and the local
  drafts and session links for those checkouts. It does not contact the machine
  or alter remote files, Git history or provider sessions.

## Automations

Automation definitions, prompts, event cursors and bounded run history are stored
in `~/.caelum/automations-v1.sqlite3`. The store holds a single-owner lock and
restricts the database, lock and SQLite sidecar files to the current user.
`CAELUM_AUTOMATIONS_STATE` or `CAELUM_STATE` can move it. The database is local
plaintext, not encrypted; event context is part of the stored prompt.

Event polling invokes the authenticated GitHub CLI as a discrete argument vector
with stdin disabled, prompts and pagers disabled, a fixed `github.com` host and
`GH_REPO` removed. Requests are read-only, bounded in time and output, and the
child is terminated as a process group on timeout. A failed poll never advances
the durable cursor. Remote labels, names, paths and commit data are validated,
bounded and collapsed to one line before they enter an event argument or prompt.

A missing pull-request event commit is fetched only after the project origin is
checked against the validated owner/repository. The fetch uses the pull-request
head ref, is bounded and non-interactive, writes no refs or `FETCH_HEAD`, does not
change the primary working tree, and requires the exact event object afterwards.
A force-pushed, stale, unavailable or mismatched ref fails the run.

Provider configuration is isolated before any prompt. Codex runs with a private
`CODEX_HOME` that excludes user, repository, skill, rule, plugin and marketplace
configuration; only authentication and session/state files are linked from the
installed home. Detectable system or managed Codex configuration fails closed.
OpenCode uses a temporary config directory and inline config with project config
disabled and fails if `/etc/opencode` exists. Antigravity rejects executable
hooks, MCP servers, plugins and permission overrides in global, workspace and
pinned-checkout customization files.

Every unattended run uses a detached managed worktree or a fresh Boat VM, never
the project's active checkout. Read-only runs reject checkout changes. Write
runs are confined to the isolated checkout. Providers execute without interactive
approval prompts and use their existing credentials. Codex authentication may be
exposed through the isolated home by symlink; automation state does not copy
provider secrets or Boat keys. Fresh VMs have a two-hour lease, are deleted on
completion or failure with bounded network timeouts, and a deletion that is not
confirmed is surfaced as a failed run rather than success. Local worktrees and
bounded, owner-only run artifacts (including the captured provider log and diff)
are retained for inspection, so prompts and produced files remain on disk until
the user removes them or the bounded artifact cache prunes them.

## Desktop launch and storage

`caelum://open?path=…` accepts a single absolute project path, then uses the same
core project validation as the CLI. It does not dispatch commands or prompts.
Workspace JSON is private, atomically replaced and locked for the desktop's
lifetime. Migration copies legacy data and preserves the sources. Credentials
remain provider-owned; they do not belong in workspace snapshots or branch metadata.

**Settings → Remote machines** uses Boat OAuth with PKCE and a temporary
localhost callback. Caelum verifies access before storing the rotating token
pair or an optional API key in macOS Keychain or Linux Secret Service.
Disconnect revokes OAuth access and removes the stored credential. The adapter exposes
account-scoped machine metadata and process names, not desktop access URLs,
environment secrets or process arguments. Boat manages credentials and tool
permissions for its integrated Codex and OpenCode conversations.
Expanding a VM tool call reads its published event for that machine and
conversation. The selected call’s command and text output stay in memory;
the workspace saves only the summary and a reference for reopening it.

Opening a VM session authorizes a dedicated SSH public key for the selected
Boat account and machine. Each attachment uses only the host key from that
Boat response. The private key stays in the machine-scoped laptop profile.
Drafts stay in the laptop workspace, scoped to the owning VM checkout. The
desktop verifies the checkout’s physical Git root and origin over SSH. Native
sessions connect to Codex only through the forwarded loopback port. File operations resolve paths
using SFTP on the VM. Caelum never sends Boat OAuth tokens, Boat API keys, or
laptop provider credentials to the VM. VM-owned ChatGPT device sign-in carries
only its one-time code and sign-in link between the VM's OpenCode service and
Caelum; the resulting credential stays on the VM, and Caelum does not persist
it or write it to logs.
