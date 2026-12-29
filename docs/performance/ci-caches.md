# CI build caches

PR and main release packaging run the same CI job with the `Swatinem/rust-cache`
shared key `aarch64-apple-darwin-build`. This preserves the existing namespace,
so the first PR can restore a main-produced cache. Native development, portable
tests and Clippy retain separate, explicit shared keys matching their previous
job IDs. Only main writes these caches. PRs restore them without creating
merge-ref copies that compete for the repository's 10 GB cache allowance.

The six Linux CI jobs share one `~/.cargo/git` archive. The portable test job
on main saves it using the desktop and core manifests that pin Rune and Boat.
Cargo still resolves the locked revisions on a partial hit. The build caches
exclude that directory using a negative glob, keeping registry and target
artifacts specific to each job. Until main seeds the shared archive, PRs can
still restore the previous combined caches.

The action still hashes the runner OS/architecture, Rust environment, manifests
and dependencies. macOS ARM and Linux architecture caches remain separate.
For native desktop tests, a fallback restore prunes artifacts older than a week,
including dependencies still in use. PRs use the merge's first parent to look up
main's cache, then switch back to the merge before Clippy, tests and previews.
Cargo validates the PR's locked dependencies and rebuilds changed inputs.
Changes to the shared CI and release workflows trigger PR packaging on both
platforms. See [CI layout](../contributing.md#ci-layout) for platform scope.

## Measurement

The pre-change audit on 15 November 2026 examined ten recent successful CI runs.
Native jobs had eight exact and two fallback hits. Packaging had six exact hits,
one fallback and three misses; its `macos-app` key could not restore the release
workflow's `<target>-build` entries. Main already held ARM and Intel release
caches. Across the larger audit, packaging step elapsed p50/p95 was 301/617 s.

Compare the cache restore log and packaging step duration on a PR changing only
this workflow against the same-revision baseline. Record the run URL, exact or
fallback hit, restored namespace and elapsed seconds separately from runner
queue/setup time. A cache hit is evidence of reuse, not an end-to-end speedup:
this action excludes workspace build products and incremental state by default,
so application compilation remains. Hosted timing needs repeated runs before
claiming a new p50/p95 or the overall feedback target.

The first hosted run with this change,
[43758097786](https://github.com/caelurium/caelum/actions/runs/43758097786),
restored `v0-rust-aarch64-apple-darwin-build-Darwin-arm64-239bdeec-cfc57aa6`
with `full match: true` from the existing main namespace. Restore took 13 s,
packaging/verification took 271 s and the complete packaging job took 304 s.
All CI jobs passed. This confirms cross-workflow reuse on the first PR run;
the single timing sample is not evidence of a new latency percentile.
