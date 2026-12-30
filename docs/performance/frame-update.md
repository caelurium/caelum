# Desktop update costs at 120 Hz

With 220 linked checkouts and 48 sessions, three UI-thread operations each
took about 20 ms: the first poll after discovery, a batch of PR replies and
a batch of Git replies. Each now takes less than 0.4 ms at the median. The
budget is 8.33 ms.
Between commits, comparing the workspace against its saved state was the
largest application cost in the quieter sample.

`Update` includes polling, handling completions, view construction, layout and
paint. A drawn frame does not require a commit. In the original capture, 600
draws spanned 5.60 s. The CPU percentiles (2.2/5.1/7.9 ms), mean update/encode
(2.1/0.7 ms) and slowest pair (36.8/1.4 ms) cover those 600 draws. The 106 FPS,
three commits and two CPU overruns cover only the last second. All ten long
gaps in that second had spaced display-link targets; two followed overruns.
Targets are scheduled times. GPU events were off, so the capture contains
no actual presentation sequence. It also has no stack trace for the 36.8 ms
frame. See [the monitor's two time windows](../../apps/desktop/src/performance.rs#L408).

## Attribution

Two passive 1 ms samples of a running arm64 v0.1.374 development build (a
different checkout) gave different profiles. In the quieter 12 seconds,
`Workspace::matches_snapshot` was on 182 of 252 `state::poll` stacks, including
62 in preference comparison and 41 comparing checkpoints. Only eight stacks
went through Rune's `commit_for`. In a busier 15 seconds, `commit_for` had 199
samples and `step_motion` had 511. Of those 511, 476 went into Rune's
[paint build](https://github.com/anomalyco/rune/blob/1544113addb086f0a1660591c9ee75b111fca348/crates/rune/src/runtime/frame/motion.rs#L429).
Motion can rebuild paint without rebuilding the application view. Persistence
still accounted for 172 of 260 poll samples under the frame step. These are
inclusive samples, not per-frame timings.

### Completion bursts

[Runtime::drain](../../crates/caelum-core/src/application/runtime.rs) takes
at most 256 worker events before command dispatch. Each
[completion in `Workspace::apply`](../../crates/caelum-core/src/application/workspace/events.rs)
checks each session for queued work. With 48 empty queues and 2,420
outstanding provider requests, the pending inbox lookup walked the same request
map 48 times **per completion**. The cost scales with both the number of
sessions and the number of outstanding requests, even when the reply concerns
Git. An [empty queue in `schedule_details`](../../crates/caelum-core/src/application/workspace/sessions.rs)
also triggered a full pending scan.

There is another route into this same loop. When the
[1,024-slot worker mailbox in `Workers::start`](../../crates/caelum-core/src/application/runtime/worker.rs)
is full, `Runtime::submit` rejects excess reads and
[Live::poll](../../apps/desktop/src/live/poll.rs#L222) immediately applies
each failure as a completion. The 256-event drain limit does not cover those
failures. The backpressure profile holds the eight normal workers, submits
2,420 provider reads and measures submission and handling all 1,396 failures.
This is a stress case; it does not imply the mailbox was full during the capture.
[Checking eligibility first in `advance_queue`](../../crates/caelum-core/src/application/workspace/queue.rs)
skips idle queues while retaining the inbox and prune barriers. Completions,
controls, approvals and streamed text still apply synchronously.

When Git adds linked checkouts, [session discovery](../../crates/caelum-core/src/application/workspace/sessions.rs#L110)
and [catalogue requests in `complete_task`](../../crates/caelum-core/src/application/workspace/tasks.rs)
used to scan a growing pending map per scope. They now index in-flight reads
once per batch. The [next sidebar `poll`](../../apps/desktop/src/live/sidebar.rs)
used to refresh the same group for every added checkout. It now refreshes
once per affected group and [compares ordered paths in `added_projects`](../../apps/desktop/src/live/sidebar.rs)
directly on ordinary ticks. In the worktree manager,
[rendering](../../apps/desktop/src/checkouts.rs#L542) and
[keyboard navigation](../../apps/desktop/src/overview/worktrees.rs#L120) both
test the current Git row against the managed set instead of starting a new
filtered listing traversal per row.

The [API poll](../../crates/caelum-api/src/lib.rs#L128) handles at most 16
calls per pass. The API profile times one session or worktree list request
through `Request::apply`, including construction of the response value. The
provider control times 60 Codex deltas across five background sessions. Both
exclude transport. Neither reproduced the completion spikes.

### Work on frames without a commit

[Persistence via `matches_snapshot`](../../crates/caelum-core/src/application/workspace/persistence.rs)
compares the saved projection even when no command is pending:
editor state, reading positions and preferences can change outside reducer
events. Attachments and checkpoint lists now
[share storage](../../crates/caelum-core/src/application/persistence.rs#L285)
with saved and in-flight snapshots until mutation. Equal shared lists avoid
walking the [attachment](../../crates/caelum-core/src/application/workspace/persistence/compare.rs#L253)
and [checkpoint](../../crates/caelum-core/src/application/workspace/persistence/compare.rs#L268)
contents. Independently allocated lists still compare by value. The
[ordered comparison](../../crates/caelum-core/src/application/workspace/persistence/compare.rs#L167)
consumes the union of saved file preferences and live checkout tab overrides
in one pass.

Rune's `schedule_tx_wakes` had 20 and 27 direct samples respectively, with
19 and 27 in `memmove`. Rune [inserts distinct unkeyed deadlines in sorted order](https://github.com/anomalyco/rune/blob/1544113addb086f0a1660591c9ee75b111fca348/crates/rune/src/runtime/motion/timer_wake/deadlines.rs#L43).
Each frame that asked for a wake one second later therefore scheduled another
poll. [Working sessions](../../apps/desktop/src/live/poll.rs#L322), visible
tool time, subagent time and the task rail now share the
[next logical second boundary](../../apps/desktop/src/state.rs#L329).
[Weekly worktree cleanup](../../apps/desktop/src/checkouts/lifecycle.rs#L46),
[daily automation cleanup](../../apps/desktop/src/automations/storage.rs#L51)
and [VM expiry](../../apps/desktop/src/remote/stats.rs#L85) use their own
keyed wall-clock deadlines. This avoids translating one timestamp to many
slightly different delays as the clocks advance.

The Performance dock samples process usage [on a worker](../../apps/desktop/src/performance.rs#L117).
Once per second [the UI](../../apps/desktop/src/performance.rs#L311) drains
the readings, computes a snapshot and requests a commit. Opening
the dock also changes the width and contents of the view. The isolated monitor
measurements below cover snapshot construction and building its elements; the
scroll and conversation comparisons include the resulting commits. Runtime-only
profiles do not call the encoded-frame observer or collect GPU timings.

## Release measurements

The first five runs on macOS arm64 reproduced the spike range. The
post-listing poll took 18.09–27.93 ms before and 0.204–0.208 ms after. The
221 PR replies took 19.95–24.14 → 0.295–0.305 ms and the 220 Git replies took
19.42–31.48 → 0.394–0.406 ms. Checking 48 idle queues with 2,420 reads pending
cost 79.54 → 0.25 µs per completion. At the old cost, 220 checks of all 48
queues alone would take 17.5 ms.

Controls varied between runs. One post-change headless interaction run
peaked at 35.81 ms and exceeded budget on 147 of 1,199 frames after startup,
versus zero in the other two runs. The large improvements in scrolling and
navigation suggested by separate runs did not hold up when alternating builds.

For the comparisons below, both release binaries were built before timing
and run in alternating order on one macOS 26.2 arm64 builder. `aea5455c` is
`acb79ba5` plus the opt-in profiles; `e46997bb` includes the fixes.
Values are **before → after**, medians of each run's statistic over five
pairs (three for the timer probe and headless replays). Peak is the median
of the run maxima; ranges include all runs. Zero timings are below clock
or display resolution.

### Worktree discovery and completion bursts

The first four operations are consecutive stages of the listing fixture,
**22.018 → 1.027 ms** in total (median of per-run sums). In the app this
work spans two polls: [`Live::poll`](../../apps/desktop/src/live/poll.rs)
checks for new sidebar projects before draining worker events.
Both versions issued 2,862 commands. The two reply batches use empty PR
results and clean Git statuses to isolate completion processing. The
saturated-mailbox test uses a separate workspace.

| Operation (ms) | Median | Range |
| --- | ---: | ---: |
| Apply listing | 1.720 → 0.648 | 1.714–1.790 → 0.630–1.278 |
| Discover sessions | 2.577 → 0.168 | 2.551–2.650 → 0.153–0.173 |
| Next poll, including group refresh | 17.706 → 0.196 | 17.548–18.039 → 0.185–0.207 |
| Take commands | 0.0072 → 0.0071 | 0.0071–0.0072 → 0.0070–0.0073 |
| 221 PR replies | 19.584 → 0.285 | 19.486–19.686 → 0.280–0.294 |
| 220 Git replies | 18.957 → 0.390 | 18.920–19.193 → 0.371–0.395 |
| Repeat listing | 0.339 → 0.246 | 0.327–0.349 → 0.243–0.252 |
| Saturated mailbox | 85.766 → 0.658 | 84.684–93.457 → 0.652–2.037 |

### Isolated UI-thread costs

These probes overlap. For example, live polling includes the sidebar. The
fixture times persistence separately, after the poll. The reading-position
case includes building a new snapshot and handling the save acknowledgment.

| Operation (µs) | p50 | p95 |
| --- | ---: | ---: |
| 48 idle queues, no pending reads | 0.46 → 0.29 | 0.58 → 0.33 |
| 48 idle queues, 2,420 pending reads | 78.33 → 0.25 | 79.46 → 0.33 |
| Empty detail queue, no pending reads | 0 → 0 | 0.04 → 0.04 |
| Empty detail queue, 2,420 pending reads | 2.38 → 0 | 2.46 → 0.04 |
| File preferences | 19.58 → 2.79 | 20.17 → 2.88 |
| Live poll | 30.29 → 6.54 | 30.67 → 6.83 |
| Sidebar poll | 29.50 → 5.71 | 31.29 → 5.88 |
| Unchanged persistence check | 91.83 → 6.33 | 97.92 → 6.67 |
| Reading-position change + save acknowledgment | 314.46 → 45.71 | 330.83 → 53.46 |
| Checkpoint equality | 14.38 → 0.04 | 14.50 → 0.04 |
| Attachment equality | 49.62 → 0.04 | 52.42 → 0.04 |
| Refresh one group, requests already pending | 231.62 → 218.50 | 238.25 → 231.54 |
| Sidebar session list | 16.42 → 16.50 | 16.67 → 16.58 |
| 60 background deltas | 43.17 → 43.67 | 51.50 → 51.83 |
| API: sessions | 30.54 → 29.38 | 32.33 → 32.96 |
| API: worktrees | 46.46 → 46.00 | 51.79 → 50.71 |
| Managed membership, 220 rows | 1,122.54 → 9.17 | 1,135.54 → 9.67 |
| Checkout availability, 220 rows | 180.42 → 172.38 | 183.67 → 179.92 |
| Build worktree section | 2,199.12 → 1,002.79 | 2,236.54 → 1,023.67 |

The monitor's 600-frame snapshot took **5.17 → 5.16 µs** and building the
dock elements took **10.76 → 10.91 µs** (median of five 1,000-call means).
These figures exclude layout and paint.

### Populated workspace at 120 Hz

Each surface runs for 600 steps. The non-commit mean subtracts time spent in
steps with commits from total time, then divides by the number of remaining
steps. Percentiles and peak cover **all** steps. The Performance dock is open
from the second row onward.

| Surface (ms) | Non-commit mean | p50 | p95 | p99 | Peak |
| --- | ---: | ---: | ---: | ---: | ---: |
| Conversation | 0.240 → 0.125 | 0.239 → 0.125 | 0.252 → 0.129 | 0.802 → 0.631 | 1.120 → 0.885 |
| Conversation + dock | 0.237 → 0.123 | 0.235 → 0.122 | 0.267 → 0.152 | 0.764 → 0.593 | 0.972 → 0.876 |
| Home | 0.224 → 0.111 | 0.219 → 0.107 | 0.241 → 0.122 | 0.613 → 0.479 | 0.798 → 0.672 |
| Overview | 0.245 → 0.133 | 0.244 → 0.132 | 0.261 → 0.143 | 0.762 → 0.604 | 0.970 → 0.722 |
| Worktrees | 0.404 → 0.288 | 0.370 → 0.257 | 0.446 → 0.296 | 4.259 → 2.745 | 5.896 → 4.682 |

The mean for conversation steps without a commit fell 48%, ranging from
0.238–0.242 → 0.125–0.126 ms. The isolated savings on unchanged persistence
and sidebar polling sum to 0.109 ms, close to the observed 0.115 ms
difference. No step exceeded 8.33 ms in either build in these paired runs;
the listing and reply bursts above happen before this steady-state phase.

Node counts matched and Rune reported zero shapes between commits. The wake
column counts steps driven by requested deadlines over the following virtual
second, with a one-frame minimum step. These are polls, not presented frames.

| Surface | Nodes | Commits | Commit p50 (ms) | Commit p95 (ms) | Wakes |
| --- | ---: | ---: | ---: | ---: | ---: |
| Conversation | 631 | 15 → 15 | 0.795 → 0.624 | 1.120 → 0.885 | 120 → 1 |
| Conversation + dock | 596 | 20 → 18 | 0.757 → 0.588 | 0.972 → 0.876 | 121 → 2 |
| Home | 434 | 15 → 15 | 0.610 → 0.477 | 0.798 → 0.672 | 121 → 2 |
| Overview | 529 | 15 → 15 | 0.744 → 0.599 | 0.970 → 0.722 | 121 → 2 |
| Worktrees | 3,490 | 15 → 15 | 4.224 → 2.720 | 5.896 → 4.682 | 121 → 2 |

The weekly cleanup probe uses an empty runtime with the same unrelated short
timer in every case. It compares the first and last 12,000 steps out of
72,000, both at exactly 120 Hz and with deterministic sub-millisecond jitter.
Keyed wall time costs more at an exact fixed step (~0.3 µs), slightly less
with jitter, and represents the deadline once across frames and clock changes.

| Weekly cleanup (µs) | First 12k p50 | Last 12k p50 |
| --- | ---: | ---: |
| Off, fixed step | 0.42 → 0.42 | 0.42 → 0.42 |
| On, fixed step | 0.42 → 0.75 | 0.46 → 0.75 |
| Off, jitter | 0.42 → 0.42 | 0.42 → 0.42 |
| On, jitter | 0.83 → 0.75 | 0.83 → 0.75 |

### Existing profiles

The [polling fixture](README.md#preview-and-persistence-polling) measures
360 samples after warmup. Its 120-session case has a 7 KiB draft and a
64 KiB attachment per session.

| Fixture (µs) | Poll p50 | Poll p95 | Persistence p50 | Persistence p95 |
| --- | ---: | ---: | ---: | ---: |
| Idle | 0.58 → 0.50 | 0.62 → 0.54 | 0.21 → 0.17 | 0.25 → 0.21 |
| Tools | 1.13 → 1.13 | 1.17 → 1.13 | 0.21 → 0.21 | 0.25 → 0.25 |
| Background stream | 1.13 → 1.08 | 1.17 → 1.17 | 0.21 → 0.21 | 0.21 → 0.21 |
| 120 sessions | 21.12 → 20.50 | 21.50 → 20.54 | 170.62 → 20.71 | 173.00 → 21.04 |

Navigation and background redraw profiles use 360 steps at a virtual 60 Hz,
including presented-focus observation. Background typing adds one input
every sixth step. Streaming navigation p95 increased by 0.08–0.15 ms. Switch
p95 with streaming ranged from 6.06–6.17 → 6.23–6.31 ms. Focus observation
alone remained at 0.01 ms p95 for that workload and 0.02 ms for plain
switches; other phases were below 0.01 ms.

| Workload (ms) | p50 | p95 | Peak | Commits |
| --- | ---: | ---: | ---: | ---: |
| Idle | <0.01 → <0.01 | <0.01 → <0.01 | 0.01 → 0.01 | 0 → 0 |
| Hover | 0.10 → 0.10 | 0.12 → 0.12 | 0.21 → 0.22 | 0 → 0 |
| Switch | 0.84 → 0.84 | 2.00 → 1.98 | 3.24 → 3.27 | 120 → 120 |
| Streaming | 0.22 → 0.22 | 1.92 → 2.00 | 2.07 → 2.13 | 125 → 125 |
| Streaming + hover | 0.26 → 0.26 | 3.04 → 3.17 | 3.19 → 3.34 | 122 → 122 |
| Streaming + switch | 1.49 → 1.48 | 6.13 → 6.28 | 6.61 → 6.84 | 258 → 258 |
| Background | 0.090 → 0.091 | 0.091 → 0.092 | 0.102 → 0.108 | 0 → 0 |
| Background + typing | 0.091 → 0.091 | 0.442 → 0.442 | 0.588 → 0.592 | 60 → 60 |
| Typing steps only | 0.437 → 0.437 | 0.462 → 0.459 | 0.588 → 0.592 | 60 → 60 |
| Foreground + background | 0.950 → 0.965 | 1.326 → 1.368 | 1.373 → 1.418 | 360 → 360 |

The [scrollback profile](scrollback.md) runs 1,920 wheel steps at 120 Hz
in an 800×948 viewport at scale 2. Background streaming adds five deltas
every sixth step. The last four rows time just the steps with commits.
Scroll offsets matched between builds, and neither build exceeded 8.33 ms
in the paired scroll runs. Opening the dock added nine commits per 1,920
steps in both builds.

| Scroll (ms) | p50 | p95 | p99 | Peak | Commits |
| --- | ---: | ---: | ---: | ---: | ---: |
| Scroll | 0.166 → 0.166 | 0.217 → 0.215 | 0.602 → 0.606 | 1.242 → 1.229 | 83 → 83 |
| Streaming | 0.191 → 0.192 | 0.245 → 0.247 | 0.652 → 0.654 | 1.253 → 1.266 | 84 → 84 |
| Scroll + dock | 0.164 → 0.164 | 0.261 → 0.266 | 0.681 → 0.671 | 1.346 → 1.339 | 92 → 92 |
| Streaming + dock | 0.190 → 0.191 | 0.345 → 0.345 | 0.719 → 0.733 | 1.617 → 1.612 | 93 → 93 |
| Scroll, commits | 0.567 → 0.569 | 0.741 → 0.746 | 1.242 → 1.229 | 1.242 → 1.229 | 83 → 83 |
| Streaming, commits | 0.584 → 0.590 | 0.796 → 0.801 | 1.253 → 1.266 | 1.253 → 1.266 | 84 → 84 |
| Scroll + dock, commits | 0.582 → 0.585 | 0.930 → 0.938 | 1.346 → 1.339 | 1.346 → 1.339 | 92 → 92 |
| Streaming + dock, commits | 0.605 → 0.613 | 1.122 → 1.125 | 1.617 → 1.612 | 1.617 → 1.612 | 93 → 93 |

### Headless renderer

The CPU times and counts below include the first frame of each 1,200-frame
trace, the only frame over 8.33 ms in each paired run. Neither these measurements
nor the runtime-only profiles measure native presentation or input latency.

| Replay (ms) | p50 | p95 | p99 | Peak | Over budget | Commits |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Six streams | 0.355 → 0.356 | 3.078 → 3.083 | 3.405 → 3.377 | 8.692 → 8.686 | 1 → 1 | 410 → 410 |
| With interaction | 0.405 → 0.404 | 3.372 → 3.382 | 3.664 → 3.675 | 8.677 → 8.752 | 1 → 1 | 439 → 439 |

## Reproduction

```sh
profile() {
  nix develop -c cargo test --locked --release -p "$1" "$2" \
    -- --ignored --nocapture --test-threads=1
}
profile caelum-desktop populated_frame_profile
profile caelum-desktop monitor_cost_profile
profile caelum-desktop deadline_growth_profile
profile caelum-core projection_cost_profile
profile caelum-core discovery_backpressure_profile
profile caelum-api api_frame_profile
profile caelum-desktop idle_polling_profile
profile caelum-desktop background_redraw_profile
profile caelum-desktop session_hover_switch_profile
profile caelum-desktop transcript_scrollback_profile
CAELUM_PROFILE_MONITOR=1 profile caelum-desktop transcript_scrollback_profile
```

The [populated fixture](../../apps/desktop/src/live/polling_tests/frames.rs#L82)
extends the evaluation workload to 48 sessions (including 42
OpenCode IDs), 32 checkpoints per session and 42 × 64 KiB of attached context.
It delivers a Git listing with 220 linked checkouts, performs sidebar discovery
and applies completion bursts in memory. It uses real reducer requests and
save acknowledgements without launching providers or writing a store. After
warmup, each phase drives 600 runtime steps at a virtual 120 Hz, 1280×1000,
scale 2, with a forced invalidation every 60 steps to sample commits separately.
These are UI-thread wall times; they exclude the native renderer, GPU and
display waits. The [standard profiles](README.md) use their own fixtures and
viewports.

The separate headless renderer runs used the [evaluation workload](README.md#headless-interaction-replay)
at 120 FPS for 1,200 frames, first without a script and then with only the
typing, navigation and paste steps. To reproduce that subset without the
review steps, run `jq 'map(select(.t >= 2))' apps/desktop/preview/evaluation.json > interaction.json`
and pass `--script interaction.json`. The macOS builder had no logged-in
WindowServer session for `--native`.
