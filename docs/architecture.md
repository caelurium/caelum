# Architecture

## Ownership

[Core](../crates/caelum-core/src) owns projects, sessions, provider processes
and persistence. The [protocol](../crates/caelum-protocol/src) is the
serializable boundary shared by the [CLI](../apps/cli/src) and
[desktop](../apps/desktop/src). Rune, focus and native editor identity belong
on the desktop side of that boundary.

## Application runtime

Follow a user action from the
[workspace](../crates/caelum-core/src/application/workspace.rs), through a
[command](../crates/caelum-core/src/application/commands.rs), to the
[runtime](../crates/caelum-core/src/application/runtime.rs). The visible
session can change while work is outstanding. The completion belongs to the
original session and request, not whichever session is visible when it arrives.
History loading and turn execution are independent lifecycles; one enum for
both would preclude valid concurrent work.

Persistence, provider cancellation and history recovery have different
latency requirements. They do not all wait in one queue. For measurements
of the path from input to visible response, see [performance](performance/README.md).

## Desktop modules

The [native desktop guide](../apps/desktop/README.md) covers development and
preview fixtures; the [desktop reference](desktop.md) covers user workflows.
Switching the visible session does not transfer ownership of its editor, draft
or reading position.

## Persistence and migration

Provider history and the Caelum workspace have different owners. A workspace
backup is not a backup of the conversations on the provider. The desktop locks
its workspace for the lifetime of the writer; restoring queued work must not
replay an unacknowledged submission. See the [snapshot and migration
code](../crates/caelum-core/src/application/persistence.rs) and
[migration record](design/rune-migration.md) for compatibility and source paths.

## Projects and services

A sidebar project groups checkouts; it is not an authority to read files from
a VM. Remote operations need the account, machine and verified checkout root.
[Remote machines](remote-machines.md) distinguishes native SSH sessions from
Boat-managed chats. [Security boundaries](security.md) describes filesystem
scope, provider approvals and which child processes Caelum can terminate.

For the local adapters see [Codex](codex.md) and [OpenCode](opencode.md).
[Pull requests](pull-requests.md) describes how branch attribution and pinned
review revisions determine which actions are available.
