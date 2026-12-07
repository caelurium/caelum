# Automations

An automation runs a saved prompt for a project on demand, on a recurring UTC
schedule, or when Caelum observes a GitHub repository event. Definitions,
cursors and run history are stored by `caelum-core`; schedules and event checks
run only while Caelum is open.

## Create and operate

Open a project's menu and choose **Automations…**. A definition has a name,
prompt, trigger, provider, execution target, permission policy and optional
model and reasoning effort.

- **Manual** runs only with **Run now**.
- **Cron schedule** uses a five-field UTC expression.
- **Check failure** watches open pull requests for failed checks or commit
  statuses.
- **Review comment** watches pull request review comments.
- **Issue label** watches issues that receive one exact label.

Use the row controls to run, pause/resume, edit or delete an automation. Pausing
stops new scheduled or event launches and removes queued scheduled/event runs;
it does not cancel a run already executing. **Run now** remains available while
paused, and manually queued runs continue. Editing the trigger resets event
cursors and removes queued scheduled/event runs; editing only the prompt,
provider, target, model or effort preserves them.

Run history shows the status, detail, checkout and provider session. Opening a
local run reopens its provider session or its isolated checkout. Fresh VM runs
save a bounded session, provider log and diff artifact locally before the VM is
deleted. Those saved files are not a resumable provider session: the VM and its
session were deleted. Completed and failed local and VM runs are all listed in
the active project's **Attention** view, which is also the project's
**Automations** sidebar entry once a run has finished.

The prompt is a small template. `{{automation}}`, `{{trigger}}`, `{{project}}`
and `{{event}}` (also `{{event_context}}`) are replaced with the saved name,
trigger label, project path and sanitized event context. Without an event
placeholder, a supplied context is appended under `Automation event context`.
Substitution is literal text; it cannot add keys, tools or executable
configuration. Unrecognised placeholders remain unchanged.

Model and reasoning effort are optional exact provider values. OpenCode requires
`provider/model` and needs a model when effort is set. Codex sends the values to
its app-server thread and turn, OpenCode appends the effort as the model variant,
and Antigravity passes `--model` and `--effort`. Unknown or unsupported values
fail the run before or at provider startup rather than being ignored.

Local provider configuration is hardened per run. Codex runs with an isolated
`CODEX_HOME`: the installed `auth.json`, session files and state databases are
linked read/write so the thread remains discoverable, while `config.toml`,
rules, skills, plugins and marketplaces are not loaded. Detectable system or
managed Codex configuration and repository `.codex` configuration make the run
fail closed. OpenCode uses a private config directory and inline config, disables
project configuration, and refuses a system `/etc/opencode` configuration.
Antigravity refuses executable hooks, MCP servers, plugins and permission
settings from global or workspace customization directories.

## Cron schedules

Schedules use the standard five fields: minute, hour, day of month, month and
day of week. Times are UTC. Names such as `JAN` and `MON-FRI`, lists, ranges and
steps are supported. Sunday is `0` or `7`. When both day-of-month and
day-of-week are restricted, either may match, as in traditional cron.

The next due time is persisted. Caelum fires at most one run for an overdue
schedule, then advances directly to the next future occurrence. This is the
recovery behaviour after the computer sleeps or Caelum restarts: a daily
schedule does not replay every missed day. Manual runs do not move the schedule.
Changing the schedule computes the next occurrence from the change time;
pausing and resuming does the same from the resume time.

## Event triggers

Caelum polls each event automation about once a minute while it is running. A
durable high-water cursor is advanced only in the same transaction that records
the event keys and queued runs. Polls overlap the cursor by five seconds and
reuse stable event keys, so repeated observations do not launch duplicate runs.
A new automation starts from its creation time; history before that baseline is
not replayed. Resuming a paused event automation starts a fresh baseline.

- **Check failure** covers open pull requests. `CheckRun` conclusions
  `ACTION_REQUIRED`, `FAILURE`, `STARTUP_FAILURE` and `TIMED_OUT`, and
  `StatusContext` states `ERROR` and `FAILURE`, are eligible.
- **Review comment** covers review comments across the project's repository.
- **Issue label** matches the exact label and ignores pull requests.

Polling is complete-or-error: a successful poll returns the whole window.
Caelum refuses a partial set at 10 pages or 1,000 occurrences and keeps the
cursor unchanged. A failed poll, including missing `gh` authentication,
permission errors and rate limits, also keeps the cursor and retries with
exponential backoff up to 15 minutes. Editing or resuming the automation retries
sooner. If a window stays above the cap, pause and resume the automation to
begin again from a fresh baseline.

Trigger polling is read-only and uses the authenticated GitHub CLI for the
project's verified `origin`. Caelum never creates a branch, ref, comment or
review for a trigger. Each event automation polls independently, so the
account's GitHub API limits apply across all of them.

Check-failure and review-comment events record the commit and pull request
reported with the event. If the commit is not already present, Caelum fetches
the validated repository's `refs/pull/<number>/head` and requires the exact
event commit afterwards. The fetch is bounded and non-interactive; it writes
objects only, never refs or `FETCH_HEAD`, and never changes the primary working
tree. A changed head, unavailable network or mismatched origin fails closed.
Fresh VMs use the same pull-request ref and exact-commit verification before a
provider starts, which also covers fork pull requests exposed by the base
repository. Labeled issues have no event commit: local runs use the project
checkout's current `HEAD`, and fresh VMs use the published base tip, when the run
starts.

## Provider requirements

Local runs require these installed provider versions and reject anything older:

- Codex `0.174.0` or newer with the app-server protocol. A detectable system or
  managed Codex configuration, or repository `.codex` configuration, is a hard
  blocker for local runs.
- OpenCode `2.4.2` or newer. A `/etc/opencode` system configuration is a hard
  blocker; OpenCode also needs `provider/model` when a model is selected.
- Antigravity `1.5.24` or newer with sandbox, session settings, model and effort
  flags. Global executable hooks, MCP servers or plugins are a hard blocker.

Fresh VMs use pinned installers for Codex `0.174.0`, OpenCode `2.4.2` and
Antigravity `1.5.24` when the image does not already provide a supported version.
Boat credentials and the provider login must already be available; Caelum does
not create an account, purchase credits or provision outside the connected Boat
account. Unsupported provider/version/target combinations fail before a prompt.

## Execution targets and permissions

Every run gets its own detached Git worktree or a fresh Boat VM.

- A local worktree is created outside the project's registered worktrees at a
  verified commit. **Read only** is verified after the turn and fails if the
  checkout changed. **Write worktree** permits edits only in that isolated
  checkout.
- A fresh VM is created per run with a two-hour lease, prepares the repository
  and executes without interactive approvals. Caelum deletes the VM and its
  environment on completion and failure paths with bounded timeouts. A deletion
  that is not confirmed makes the run fail with a distinct cleanup detail instead
  of reporting success; the lease expires the VM if Caelum stops first. Local
  files and the active checkout are never used as the execution directory.

Provider credentials remain under the installed provider's or Boat account's
control; automation state does not copy them.

## Concurrency and recovery

Runs are queued durably. By default at most four runs execute at once, with at
most one run per automation, so events that arrive during a run wait rather than
overlap it. Queued work survives a restart.

A run exceeding its two-hour deadline is marked failed. A worker that finishes
after that deadline may add its checkout or session links to the terminal run,
but cannot replace the terminal status or detail. On startup, any run still
marked running is failed with “Caelum stopped before this run finished.”

Deleting a definition removes its saved run history. A worker already executing
is not cancelled, and its late completion is discarded if the definition is
gone.

## Known limits

- Model and effort fields accept exact provider identifiers rather than a
  provider-discovered picker. Unsupported identifiers fail the run.
- The four-run global and one-run-per-automation concurrency limits are fixed in
  this version; they are enforced but not user-configurable.
- Local Codex refuses detectable managed or system configuration rather than
  interpreting it; administrators must remove it or use a different target.
- Restart does not resume an in-flight provider turn; unfinished attempts are
  marked failed and remain in history.

## Retention and storage

Definitions and run history live in
`~/.caelum/automations-v1.sqlite3`. `CAELUM_AUTOMATIONS_STATE` overrides the
database path; otherwise `CAELUM_STATE` places it beside the workspace state.
The database is opened with a single-owner lock and private file permissions.

- At most 100 automation definitions are kept per project.
- At most 100 terminal runs are kept per automation, with 200 terminal runs
  retained globally.
- At most 2,048 event keys are kept per automation for deduplication.
- Queued and running runs are not pruned by the terminal-history limits.
- Local run worktrees are retained for inspection. They are not removed when run
  history is pruned; Caelum places them under the system temporary directory
  (`caelum-automations`) or `~/.cache/caelum/automations`. Fresh VM artifacts
  live beside the workspace state, are owner-only and bounded per file (8 MiB
  patch, 1 MiB session and provider log); at most 220 artifact directories are
  retained.

The database contains prompts and event context. It is protected by local file
permissions but is not encrypted at rest.
