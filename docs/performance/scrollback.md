# Long-session scrollback

## Transcript residency

Run in a fresh process, without parallel tests:

```sh
nix develop -c cargo test --locked --profile dev -p caelum-desktop transcript_residency_profile -- --ignored --nocapture --test-threads=1
```

The profile mounts an 800×948 headless window at scale 2, switches through
each session, edits the first draft and closes the other tabs ten times.
Closing a tab retains its session. RSS samples (bytes) cover the process before
setup, after mounting, after each cycle and after dropping the runtime. Allocator
and font caches may survive teardown. Missing samples are null.

The small workload has two 100-entry sessions. Large uses the 1,000-turn
scroll fixture with five background sessions receiving deltas between cycles.
Media replaces one background history with 100 file changes and five embedded
images. For sustained frame timings use the separate scroll replay below.

The folded-row cache used to reserve space for a disclosure on every row,
including plain text. Storing disclosure data separately reduces the inline
stride from 112 to 24 bytes on 64-bit hosts, saving 88,000 bytes per 1,000
ordinary slots. Each folded group now needs one allocation. A compile-time
budget limits the inline row to three machine words.

### Sample on Apple M4, macOS arm64

Optimized test profile, one fresh process per revision, before adding the
third workload. Times are CPU milliseconds through the next headless frame,
not presentation latency. Open includes fixture creation and simulated warmup.

| Workload | Row storage | Open | Switch p95 | Input p95 | RSS after cycle 10 (MiB) |
| --- | --- | ---: | ---: | ---: | ---: |
| Small | Inline | 36.08 | 3.76 | 1.61 | 62.1 |
| Small | Separate | 35.88 | 3.45 | 1.44 | 61.4 |
| Large | Inline | 36.97 | 5.28 | 5.62 | 106.8 |
| Large | Separate | 33.01 | 4.31 | 2.60 | 104.6 |

Only the layout saving is deterministic. Ten input samples make p95 the
slowest sample. For regressions compare medians of five isolated runs on the
same host and build profile. Investigate a repeatable >20% rise in input or
switch p95, or >8 MiB RSS growth between cycles 3 and 10. Check a longer
capture before attributing growth to a leak.

### Linux x86-64 cross-check

With the separate disclosure storage, the media workload took 71.44 ms to
mount after the other workloads, 12.40 ms p95 to switch and 8.30 ms p95 to
edit. RSS grew 1.38 MiB between cycles 3 and 10. In the same optimized test
process, `transcript_scrollback_profile` measured 1.67 ms p95 CPU time per
frame without streaming and 2.05 ms with background deltas (1,920 frames
each). These are single-run observations, not cross-platform targets.

## Visible-row invalidation

The transcript's visible-row observer maintains the mounted-entry set and current
timeline prompt. Those are bookkeeping for later handlers and polling; changing
them does not itself change the view. Previously, crossing a visible row boundary
returned `true`, requesting a full application view rebuild. That repeated the
history visibility scan and construction/layout of the mounted rows.

The observer now returns a view change only when it queues an image request whose
loading button must become disabled. It still schedules the existing poll; newly
visible patch inputs are prepared there and redraw when their document changes.
Rune's virtualization continues to mount newly encountered rows.

Regression coverage checks that scrolling within mounted rows updates the timeline
prompt without a view commit, and that newly revealed patch previews, image busy
and error states, and session-owned reading positions still update. Existing
transcript identity, history prepend, copy, streaming-anchor and editor tests remain
registered.

## Workload and measurement boundaries

Traced native scroll runs enable Rune's frame observer. The phase report joins
actual presentation intervals and signed target lag to drawn frames by sequence,
even when the callback arrives in a later phase. Positive lag means the frame
appeared after its scheduled target; it is not input latency or queue depth.
Missing timing samples stay missing. Gate counts are individual events received
during the phase, unlike the monitor's count of long gaps containing each event.

On a 120 Hz Mac, a default `AutoVsync` replay recorded 1,918 draws in the
16 active seconds. Of 1,914 reported presentation intervals, two exceeded
12.5 ms. Both directions had 8.33 ms p99 intervals and 16.67 ms p95 target
lag. The trace accounted for all 19,251 records. This fixed-step fixture
does not reproduce the frequency of drains seen during interactive scrolling.

An exploratory FIFO / immediate / double-buffered FIFO comparison in forward
and reverse order favored ordinary FIFO for cadence. Immediate reduced target
lag but had 267–282 intervals over 12.5 ms per run; double buffering had
62–67 versus one for FIFO. These initial counts used callback receipt times
between the first and last workload events and predated the trace footer fix,
so they are directional only. Keep the default presentation policy.

The [native latency runner](native-latency.md#long-session-scrollback) now supports
`scroll` and `scroll-streaming`. Both use a selected 3,000-entry history containing
variable-length Markdown, Unicode, code and tool calls, with every third tool
expanded. Five other sessions contain 2,000 entries each. The streaming variant
applies 1,900 background deltas during the 19-second run.

The native replay requests 1,920 24-point scroll steps on fixed 120 Hz deadlines:
eight seconds up through history and eight seconds back down, after two seconds of
warmup. The view is not explicitly invalidated by scroll requests. Coalesced
requests retain their accumulated distance, and subsequent requests use the drawn
offset to account for virtual-height corrections. Offset movement and all request
completions are validated. A separate CPU-only wheel replay uses the same content
and stays in transcript padding so nested tool scrollers cannot consume the input.

Active-pass metrics follow the [native latency boundaries](native-latency.md):
`frame.cpu` is update + encode, and callback intervals expose scheduling, not
scanout. The replay omits OS input, trackpad momentum, nested tool scrolling,
providers and storage. It does not establish that every scrollback-lag source is
resolved.

Native commit counts cover the difference between the first and last observed
draw callback in each pass. Whole-capture frame metrics retain launch and settling;
the active-pass distributions exclude them. Resource samples cover 15 seconds,
including warmup and most scrolling, rather than the full process lifetime.

## Rebuild attribution

One before/after CPU-only wheel replay made the same 1,920 moves and reached the
same starting, turnaround and ending offsets in both builds. View commits fell
**376 → 81** when idle and **377 → 93** with background streams. This isolates the
removed rebuild requests; it is not a repeated native latency result. Newly mounted
virtual windows and actual UI changes still require commits.

## 120 Hz scroll replay, 13 December 2026

Compared `69020bfe` with drawn-rectangle bookmarks during scrolling and a
half-screen buffer on each side of the transcript. The 1,920-step runtime
replay went from 1,882 to 87 view commits without background streams and
from 1,908 to 89 with streams. Both traversed the history in both directions;
the smaller buffer changes the estimated heights of unmeasured rows.

For the rendered comparison, alternate the two optimized development binaries
on the same macOS builder (ABBA twice). Use `--latency-workload scroll --size
1280x1000 --scale 2 --fps 120 --realtime --at 5.9 --snap scroll.png --script
scroll.json` with:

```json
[
  {"t":0.6,"type":"scroll","key":"live-transcript-0","dy":16000,"dur":2.5},
  {"t":3.2,"type":"scroll","key":"live-transcript-0","dy":-16000,"dur":2.5}
]
```

| Rune headless frame CPU | Before | After |
| --- | ---: | ---: |
| Median of run p95s | 8.43 ms | 3.59 ms |
| Median of run p99s | 9.16 ms | 4.48 ms |
| Frames over 8.33 ms, excluding startup | 125 / 2,832 | 2 / 2,832 |

Per-run over-budget counts were 1/41/43/40 before and 1/0/1/0 after.
The clock drives rendering at 120 Hz including forced frames at rest; these
measurements show CPU headroom, not the display's actual presentation rate.

### Replay with the performance monitor open

Compared `d79ac334` with completed-reply Markdown reuse and smaller virtual
windows for flat feeds and remote transcripts. Use the same ABBA sequence twice
at `1512x1100`, scale 2, ending at 6.5 s. Open the palette with Cmd+K at 0.15 s,
paste `Toggle performance monitor` at 0.35 s, press Enter at 0.55 s, and start
the two scrolls at 1.2 and 3.8 s. Confirm `performance-monitor` in the final tree.
For concurrent replies, replace `--latency-workload scroll` with
`--evaluation-workload`.

| Frame CPU, median of four run percentiles | Before p95 / p99 | After p95 / p99 | Over 8.33 ms before → after |
| --- | ---: | ---: | ---: |
| Long transcript | 3.00 / 5.33 ms | 2.21 / 3.52 ms | 8 → 4 of 3,120 |
| Six concurrent replies | 7.72 / 13.26 ms | 7.64 / 12.81 ms | 113 → 117 of 3,120 |

Host load varied; the concurrent replay still missed the CPU budget about
4% of the time. In a separate `session-feed-many` replay, searching for
`Historical` and scrolling 4,200 points out and back reduced the final layout
from 1,420 nodes to 580 with the same 1,276 glyphs at this window size.

### macOS display-link pacing

The scripted clock does not exercise macOS display-link admission. Rune
`9396dcb` required half a refresh period between submission and the next
tick. At 120 Hz, even a 4.4 ms draw can leave too little time (3.93 ms) and
skip alternate ticks. [Rune #3002](https://github.com/anomalyco/rune/pull/3002)
reduces that minimum to a quarter period and rejects stale ticks.

With a simulated 120 Hz clock, targets 1.5 periods ahead, and constant 4.4 ms
or 6.0 ms work, the two revisions' `permits_paced` functions admitted 60 and
120 ticks per second respectively. At 6.5 ms both admitted 60. These are
scheduling decisions, not measured display FPS. For a native comparison,
check the monitor's frame-start gaps during continuous scrolling: a median
near 8.3 ms means consecutive refreshes, versus 16.7 ms for alternate ones.

## Native results, 15 November 2026

The baseline is `fc91bac` (base `60115a0` plus the scrollback harness); the production
change is `b84b805`. Both normal release bundles were built from those sources
before committing, so their capture metadata reports `60115a0` and a dirty tree.
The [content-free measurement record](scrollback-2026-11-15.json) retains executable
hashes, all 24 native attempts, per-run distributions, counts and resource/window
observations. Four preliminary captures are retained separately from the paired
batch; one failed its front-window check.

The primary comparison attempted five alternating before/after pairs per workload.
All 20 captures passed the workload and window checks, with the same observed
**800 × 948-point** bounds. No pairs were excluded. Every capture completed all
1,920 requests, the streaming captures applied all 1,900 deltas, and trace footers
matched without drops or anomalies. Two unexecuted fixture requests per capture
are intentional; no provider or tool process runs.

The host was an Apple M5 Pro / 24 GiB, macOS 26.5.1, on AC power in automatic mode,
with dark appearance on the built-in Retina display. Builds/tests were stopped.
Refresh rate and unrelated desktop activity were not controlled. Both builds used
the same latency, resource and window observers; their overhead was not remeasured.
Periodic [window observations](native-latency.md) do not prove continuous keyboard focus.

Values below are medians of per-run percentiles, in **milliseconds**. “Up” visits
older rows; “return” scrolls back through the visited region.

| Workload / pass | Frame p50 before → after | p95 before → after | p99 before → after | Per-run p95 range before → after |
| --- | --- | --- | --- | --- |
| Idle / up | 1.06 → 1.04 | 3.91 → 4.01 | 4.30 → 4.63 | 3.88–4.03 → 3.85–4.45 |
| Idle / return | 1.01 → 1.00 | **3.67 → 1.46** | 3.98 → 4.15 | 3.59–3.69 → 1.42–1.53 |
| Background streams / up | 1.11 → 1.10 | 4.12 → 4.24 | 4.53 → 4.82 | 4.00–4.35 → 4.07–4.85 |
| Background streams / return | 1.08 → 1.07 | **3.86 → 1.58** | 4.11 → 4.39 | 3.74–4.26 → 1.43–1.68 |

Return-pass frame p95 improved **57.9–60.8%** in every idle pair and **55.8–63.0%**
in every background-streaming pair. First-pass frame p95 did **not** improve:
medians rose about 3%, with overlapping ranges, and median frame p99 rose in both
passes. The expensive newly mounted-row frames remain a follow-up target.

Median native view commits fell **327 → 68** on the idle outward pass and
**322 → 68** with background streams; both return passes fell **180 → 45**.
Outward draw-callback interval p99 improved **16.41 → 13.52 ms** when idle and
**16.51 → 13.60 ms** with background streams, with disjoint per-run ranges. Return
interval p99 was **14.03 → 13.41 ms** and **14.50 → 13.57 ms**, respectively.
These are application draw-cadence observations, not display presentation timings.
All active-pass update + encode samples were below 8.33 ms, but callback tails and
request coalescing still prevent a claim of consistently smooth 120 Hz.

Median sampled process CPU while scrolling fell **25.43% → 21.33%** without streams
and **27.98% → 23.89%** with background streams: approximately **16.1%** and **14.6%**
relative reductions.
Per-run ranges were 24.62–25.79% → 20.91–21.85% and 27.24–28.31% → 23.35–24.82%;
100% is one fully occupied core. Median RSS was **126.81 → 126.25 MiB** and
**127.19 → 126.95 MiB**, with overlapping ranges. These short samples do not
establish sustained memory or energy behavior.

All 12 light/dark 2× PNG pairs were byte-identical at 800 × 620 points: `messages`,
`tools`, `patch-long`, `images`, `compact` and `inspector`. Representative messages,
patch and image captures were visually inspected. Raw bundles, traces, reports and
previews remain under ignored `apps/desktop/profile-results/scrollback-2026-11-15/`.

## Reproduction

Preserve a release bundle from each revision, including the identical workload
harness in the baseline. Stop builds/tests and alternate before/after order:

```sh
nix develop -c make app
python3 scripts/profile/native_latency.py \
  --app path/to/Caelum.app --workload scroll --runs 1 \
  --output apps/desktop/profile-results/scrollback/pair-1-before
```

Repeat with `scroll-streaming`, reversing order in alternate pairs. Retain every
attempt. Exclude a complete pair if either capture fails workload/window checks or
their observed bounds differ; never filter on timings. The native runner samples
CPU/RSS for 15 seconds and WindowServer every 0.5 seconds through app exit.

For the isolated CPU-only replay:

```sh
nix develop -c cargo test --locked --release -p caelum-desktop \
  transcript_scrollback_profile -- --ignored --nocapture --test-threads=1
```

This replay uses an 800 × 948-point viewport at 2× scale and a virtual 120 Hz clock.
It measures wheel dispatch, background event application and runtime frame work,
excluding native encoding and presentation. Its timings cannot replace the native
comparison.
