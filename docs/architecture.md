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

Core validates project roots and scoped paths. Checkouts group under a project
while retaining independent provider sessions and drafts. Worktree creation uses
Git's native APIs and stable per-repository storage. Removal checks active work,
pending requests and Git dirty/locked state; it preserves branches and commits.

`SessionBranches` records branches during unambiguous execution, retaining earlier
branches across restart/archive. Concurrent sessions in the same checkout do not
claim each other's changes. Linked worktrees remain independent. Provider-native
metadata can seed Codex history; idle sessions keep their historical associations.
Session branch tracking and worktree mutations each have a single owner behind a
bounded Tokio mailbox. Their blocking Git and SQLite operations run on dedicated
threads; worktree listings do not have to wait for the mutation queue.
Each workspace metadata database connection also has a single mailbox owner.
Cloned handles submit whole transactions to that owner.

GitHub operations use authenticated `gh` through bounded subprocesses. Discovery
follows recorded branches and stacked bases, deduplicating canonical PR URLs.
Files and feedback paginate against the expected head/base. Review generations
reject late pages even after a same-head refresh. Mutations remain locked across
navigation/refresh and pin the displayed head. GitHub enforces merge permissions
and repository rules. Selected feedback becomes editable composer context.

Review opening reads the last overview/files from disk alongside a fresh details
request. `github/cache.rs` owns the best-effort SQLite cache at the workspace
snapshot path plus `.pr-cache-v1.sqlite3`, preserving isolated state overrides.
Canonical PR URLs share entries across worktrees; file pages additionally pin both
base and head commits. The cache retains at most 128 overview/page records and
32 MiB of JSON, with a 4 MiB per-record limit and seven-day expiry. Eviction reclaims
SQLite pages. All cache I/O runs on service workers; cache failures fall back to
GitHub. Read-only review tasks bypass draft saves after workspace restoration.

Cached overviews remain labelled until live details arrive, and do not provide
current checks or merge actions. Matching commits retain cached files; either
commit changing invalidates files and old in-flight pages. Uncached file pages
use the details snapshot followed by the files request and a final canonical
URL/base/head validation, avoiding a redundant pre-files request.

## Automations

`caelum-core::automations` owns definitions, durable cursors, event deduplication,
run admission, schedule evaluation and the execution-target adapters. A
single-owner SQLite store at `~/.caelum/automations-v1.sqlite3` keeps one lock
file and uses transactions so an event cursor cannot advance without its queued
runs. Views are published to the desktop without blocking its renderer; command
acks are bounded.

One control actor owns timers, polling and claims. Cron schedules are five-field
UTC expressions with persisted next-due times; overdue occurrences coalesce to
one run and advance to the next future time. Event definitions poll on worker
threads and advance a durable high-water cursor. Stable event keys, a short
cursor overlap and generation checks prevent duplicate or stale launches;
terminal-history limits bound retained runs. Source polls either return the
complete window or fail without advancing the cursor; failures retry with
bounded backoff.

Execution workers prepare a detached local worktree or a fresh Boat VM, never
the active checkout. Event commits missing locally are fetched from the
validated origin's pull-request ref and re-verified before checkout; the fetch
writes objects only and never publishes refs or touches the primary tree.
Provider configuration is isolated or rejected when executable customizations
cannot be verified. The policy bounds whether the provider may edit its managed
checkout, and read-only completions re-verify the worktree is unchanged. Running
attempts have a deadline; late worker results may add artifact links but cannot
rewrite terminal state. Restart marks unfinished attempts failed. Fresh VM
deletion is confirmed explicitly and a cleanup failure is reported as a failed
run. The desktop exposes definitions, run history and local run artifacts in the
project Automations surface, with a sidebar Attention entry listing completed
and failed local and VM runs. See [automations](automations.md).
