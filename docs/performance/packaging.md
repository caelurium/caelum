# Native packaging compilation

`package_macos_assets.sh` requests both shipping packages in one locked release
Cargo invocation through `package_macos_app.sh --with-cli`. Cargo resolves the
shared dependency features together; the desktop and CLI no longer rebuild
`caelum-core` separately with different feature sets. There is no unchecked
reuse or skip-build flag. The desktop-only helper remains available for `make app`.

Packaging still checks app metadata, architecture, ad-hoc signatures, allowed
dynamic libraries, extracted CLI version/help, mounted DMG contents and packaged
cold/warm URL handling, hidden-window reopening, draft restoration, quit and
updater installation/rollback. The release workflow uses this same path on
native Apple Silicon hosts and retains Cargo build timing reports.

CI [skips optimization](../../.cargo/ci.toml) for the core and desktop crates
when compiling tests, the updater harness and the preview executable. These
crates rebuild on each runner; dependencies keep their cached optimization level.

PR package jobs use [release profile overrides](../../.cargo/pr-package.toml).
They keep the cached release dependencies and thin LTO, but split the core, CLI
and desktop crates into 16 codegen units at optimization level 1. On a cold cache, the
[PR setup](../../scripts/release/configure_pr_package.sh) applies the cheaper
settings to dependencies for the missing profile too. Manual and release builds
use the shipping profile; measure binary size and runtime on those artifacts.

## Release code generation experiment (16 December 2026)

On a Nova Apple Silicon builder at `1cbd3f9d`, the combined desktop and CLI
release build with thin LTO produced the following results. Each warm build
cleaned only the four workspace packages. The run order was 1, 16, 16, 1, 1,
16 codegen units, with the first build of each configuration excluded as warmup.

| Codegen units | Warm builds | Stripped desktop bytes |
| --- | --- | ---: |
| 1 | 143 s, 143 s | 73,952,768 |
| 16 | 88 s, 88 s | 87,333,056 |

Sixteen units saved 55 seconds but increased executable size by 18%. Keep the
current release profile pending runtime and packaged-size measurements. These
are compilation times, not end-to-end hosted release timings.

## Measurement method

Use the same source revision, machine, toolchain, target and release profile.
Warm the external dependency artifacts for both variants first. Before each
timed run, clean only `caelum-protocol`, `caelum-core`, `caelum-desktop` and
`caelum-cli` with `cargo clean --release --target <target> -p <package> ...`.
This models the workspace compilation that remains after a dependency-cache
hit, rather than comparing an initially cold dependency build against a warm one.

Alternate the original separate-build asset script with the combined-build
script under the shared [measurement controls](README.md). Include the complete
packaging/verification pipeline in elapsed time; record Cargo durations separately
from signing, DMG creation and smoke checks. Retain logs and timing JSON in ignored
`apps/desktop/profile-results/`. Inspect compilation logs to confirm that only
workspace crates were rebuilt in the matched runs. macOS release packaging supports
only Apple Silicon; Linux uses its separate asset pipeline.

## Local result, 15 November 2026

The unchanged Rust source at `2d7d56c` was packaged for
`aarch64-apple-darwin` with Rust 1.95.0 on a 15-core Apple M5 Pro, 24 GiB RAM,
using the release profile (thin LTO, one codegen unit). After warming both
variants, the run order was separate, combined, combined, separate. Only
workspace crates compiled in these matched runs; `caelum-core` compiled twice
per separate run and once per combined run.

| Build strategy | Full packaging runs (seconds) | Median (seconds) |
| --- | --- | --- |
| Separate desktop and CLI | 113.24, 111.93 | 112.59 |
| Combined desktop and CLI | 94.35, 91.23 | 92.79 |

This reduced local warm-dependency packaging elapsed time by about **18%**.
Every run passed the complete asset and packaged lifecycle checks. The initial
warmup runs (137.16 s separate, 85.84 s combined) are excluded because the first
also rebuilt external dependencies. This is a small, same-host ARM comparison,
not a hosted CI percentile, cold-build result or Intel speedup claim.
