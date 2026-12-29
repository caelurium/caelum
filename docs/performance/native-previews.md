# Native preview capture

`make previews` builds the desktop once and captures the complete scene and
interaction catalogue in both themes and viewport sizes. Captures run in a
bounded pool of up to four processes (limited by CPU count). To reduce local
resource usage or compare sequential behaviour:

```sh
nix develop -c python3 apps/desktop/preview/capture.py \
  apps/desktop/preview-results --workers 1
```

For a quick iteration, run `make previews PREVIEW_ARGS="--changed-since origin/main"`.
This captures the common smoke scenes plus the [PR scene map](../../scripts/dev/ci_scope.py)
for changes since the merge base, including staged, unstaged and untracked files.
Use `HEAD` for local edits only. Add `--only LABEL` for an extra interaction
or `--binary PATH` to reuse a current build. Both themes and sizes still run.
The map is selective; run plain `make previews` for full coverage.

Each capture owns its PNG, tree JSON, input script and log. A child has a 60-second
timeout. A rerun removes that capture's previous outputs before starting, and a
successful child must produce a PNG and parseable tree. Failures retain logs,
allow the remaining captures to finish, and fail the overall command. CI uploads
these artifacts on failure as well as success. `manifest.json` records every
expected capture, outcome and elapsed time in deterministic catalogue order.

The nightly workflow links to the previous successful scheduled capture when
the commit is identical and its catalogue is still available and under 36 hours
old. A skipped night produces no artifact, so the next night captures again.
Manual dispatch always captures a fresh catalogue.

## 13 December 2026: virtual time first

Run expectation-backed scenes with `--settle` on Rune's virtual clock. Only a
missing expected element, text or state warrants a real-time retry at the next
deadline. A crash, timeout or malformed artifact still fails immediately.
The manifest separates `build_seconds` from capture `elapsed_seconds` and
records per-state attempts and total retries.

Local macOS, same optimized dev binary from `9ffb264f`, all 1,520 states:

| Schedule | Workers | Cargo build | Capture | Retries |
| --- | ---: | ---: | ---: | ---: |
| Real time first | 4 | 39.83 s | 218.16 s | 0 |
| Virtual first | 4 | 3.90 s | 56.56 s | 18 |
| Virtual first | 2 | 0.47 s | 102.82 s | 12 |

Build cache warmth varied. Compare capture only: 74% less wall time at four
workers. Previously 452 children took over 1.5 s each. On Aegis, median of
11 independent `work-fold` launches (1280×1000, dark, scale 1): `--version`
6 ms, initial tree 24 ms, settled tree at 1.6 virtual seconds 114 ms, settled
tree plus PNG 137 ms. The 23 ms difference includes rendering, readback and
file I/O, not just compression. Rune's headless runner owns a process-wide
timeline and initializes the renderer per run. Sharing it would require an
upstream reset boundary for scripts, clocks and app state; keep child isolation.

CI baseline: [run 49048772656](https://github.com/caelurium/caelum/actions/runs/49048772656)
spent 12m24s in the combined build/capture step. Compare subsequent CI logs
using the separate build and capture lines, not the local timings.

## Local measurement, 15 November 2026

The workload was all **700 states**, using the unchanged desktop source at
`2d7d56c`, its optimized development binary, scale 1, both themes, and the existing
800×620/1280×1000 viewport rules. The host was a 15-core Apple M5 Pro with 24 GiB
RAM. No builds or other tests ran concurrently. The original sequential script
took 93.99 s including a 16.31 s build.

The bounded implementation was then measured without rebuilding, in worker
order 1, 2, 4, 4, 2, 1. These timings include child startup, capture, output
validation and manifest creation:

| Workers | Runs (seconds) | Median (seconds) | Completed per run |
| --- | --- | --- | --- |
| 1 | 72.08, 73.83 | 72.95 | 700/700 |
| 2 | 35.29, 35.24 | 35.27 | 700/700 |
| 4 | 20.02, 20.28 | 20.15 | 700/700 |

Four workers reduced capture elapsed time by about **72%** against the matched
one-worker control. These are local capture measurements, not hosted CI p50/p95
or app input-latency measurements. Hosted runner queue/setup and compilation
remain separate costs.

All runs produced exactly the baseline's PNG filenames and complete tree/log
sets. Byte comparisons found 1–4 differing PNGs per run and 14–17 differing trees:
existing fixture attachment IDs contain process/time values, shell durations
vary by 0.1 s, and session ordering can vary across a wall-clock boundary. These
differences were inspected alongside native light/dark images; byte-for-byte
determinism is not claimed. Keep per-run manifests and captures in ignored
`apps/desktop/profile-results/` when repeating the workload.

## Hosted observation

The preceding sequential
[CI run 43748407072](https://github.com/caelurium/caelum/actions/runs/43748407072)
captured the same 700-state catalogue in a 470 s capture step. The first parallel
[CI run 43758940877](https://github.com/caelurium/caelum/actions/runs/43758940877)
used three workers (the hosted CPU count) and took 318 s, including its 0.85 s
Cargo build check. Desktop/core Rust source and the catalogue were unchanged
between these revisions. All CI jobs passed. This single hosted pair observed a
32% lower capture-step duration; runner variability and queue time still require
more samples before estimating end-to-end percentiles.
