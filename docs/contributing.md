# Contributing

Keep changes focused and follow the existing Rust modules. Application state,
provider behavior and filesystem/Git/GitHub operations belong in `caelum-core`;
native editors, focus and rendering belong in `apps/desktop`.

## Rust structure

[`rust-structure.json`](../.github/rust-structure.json) holds the enforced file,
test and folder limits. `make structure` runs the pinned checker and the local
repository contracts against `apps/` and `crates/`; the first run downloads the
checker into the user cache. It needs Python 3.11+ and Git, not Nix.

Existing oversized files have explicit ceilings in
`scripts/structure/exceptions.txt`. New exceptions and increases fail against
the PR's base revision. Extract the area being changed before adding behaviour
to an over-cap file, in a separate structural PR. After reducing a violation,
run `make structure STRUCTURE_ARGS=--update-exceptions` to lower its ceiling or
remove it. The checker verifies these reductions too.

## Checks

Run [`make check`](../Makefile) from the repository root. It runs structure,
formatting, Clippy, Rust and Python tests. On Linux, install the
[desktop build prerequisites](linux.md); `make check` wraps desktop tests in
`dbus-run-session` automatically. Portable-only checks can select
`-p caelum-core -p caelum-protocol -p caelum-cli`.

The desktop test modules drive Rune's real runtime with keyboard/pointer
input and injected application events. It covers draft ownership, focus,
streaming, approvals/questions, bounded long histories and large reviews.
Core tests use fake provider processes and local HTTP servers for deterministic
protocol, recovery and lifecycle checks. Real-service smoke tests are opt-in;
see the [desktop development guide](../apps/desktop/README.md).

In the dev shell, `python3 scripts/dev/smoke_native_workspace.py` exercises
SFTP, Git, a fake Codex app-server and OpenCode v2 startup and reuse in a
temporary checkout over pinned loopback SSH. The fixture requires Python with
`asyncssh`. Pass
`--real-codex /path/to/codex` to stream a turn and recover its history after
restarting the server and changing the host key. Add `--approval` to drop SSH
while Codex waits for permission.
A loopback Responses fixture counts model requests before Send and after
reconnect. The fixture uses an isolated home and a fake OpenCode CLI and API.

To exercise OpenCode runner provisioning on an existing Boat VM, set
`CAELUM_TEST_BOAT_VM`, `CAELUM_TEST_BOAT_REPO` (GitHub `owner/repo`) and
`CAELUM_TEST_BOAT_ROOT` (the VM's verified Git root). With Boat connected in
Caelum, run `nix develop -c cargo test -p caelum-core live_boat_runner_provision_and_reopen -- --ignored`.
This uses a temporary installation and service registration on the selected VM
and checks checksum rejection and reopening without submitting a prompt.

Build the signed macOS Dev bundle with:

```sh
nix develop -c python3 scripts/dev/macos_app.py --build-only
```

For visual changes, run `make previews` and inspect light/dark, inspector,
compact and settings scenes. Native frame measurements are described in
[performance](performance/README.md).

## CI layout

[`ci.yml`](../.github/workflows/ci.yml) is the single CI entry point for pull
requests. The release workflow calls it against the exact versioned release
commit and publishes its verified package artifacts. CodeQL analysis and PR
labeling have their own workflows.

[PR scope](../scripts/dev/ci_scope.py) compares the merge with its first parent.
Documentation-only PRs run structure and Python checks. When the only non-doc
changes are Rust sources under `apps/desktop/src/`, CI skips portable Rust lint
and tests. Desktop lint and tests still run on macOS and both Linux architectures.
Manifests and build scripts always run the full matrix.
Desktop PRs capture common scenes and extra scenes for mapped areas in both
themes and window sizes.
The full catalogue runs nightly or via **Desktop previews** in Actions.

Shared packaging inputs (CI and release workflows, manifests, release tooling
and assets) build all packages. CLI, startup, persistence and updater changes
alone build macOS and the x86_64 AppImage. Linux packaging changes always build
both AppImages. Changes limited to one platform's packaging scripts skip the
other platform's packages and macOS desktop tests.
The preview workflow selects native previews without building packages.
Local build configuration and the CodeQL, contribution and labeling workflows
alone also skip macOS jobs. Dispatch **CI** on a branch for all packages and
previews without publishing a release.

Platform details live in [`ci.yml`](../.github/workflows/ci.yml) and the reusable
[`linux-desktop.yml`](../.github/workflows/linux-desktop.yml), which CI calls for
both architectures and which also supports manual dispatch. Ubuntu 22.04
preserves the AppImage's glibc 2.35 compatibility baseline.

Rust CI jobs upload `cargo-timings-*` artifacts for 14 days, including failed
builds; packaging and the macOS development helper leave matching reports in
`target/cargo-timings/` locally. See [CI build caches](performance/ci-caches.md)
for cache layout and measurement guidance.

## Merging

Branch protection is configured separately in GitHub; these workflows do not
define required checks. The `main` ruleset requires an up-to-date PR branch and
these six checks: `rust-tests`, `rust-lint`, `rust-format`,
`native-desktop-tests`, `rust-structure` and `release-package`. Their names
remain stable because the ruleset refers to them directly.

Update your branch and rerun CI if another PR lands first. Linux checks
are not required by the current ruleset. Release publication
requires the entire reusable CI run to succeed, including Linux tests and
packaging for tags that ship Linux assets.
