# Development

## Prerequisites

- macOS 13 or later and Xcode Command Line Tools, or the [Linux desktop prerequisites](linux.md)
- Rust **1.99.1**, including `rustfmt` and `clippy` (`rust-toolchain.toml`)
- Python 3.11+ for previews, packaging and release-script checks
- A configured [Codex](codex.md) or [OpenCode](opencode.md) installation for live sessions
- Authenticated GitHub CLI (`gh`) for pull requests

`nix develop` supplies the Rust, Python and Make tools. macOS platform tools must
be installed on the host. Rune and rune-kit are revision-pinned; all workspace crates
share the root `Cargo.lock`. The Linux shell supplies desktop build libraries;
the host supplies the desktop session, portals and Vulkan driver.

## Commands

```sh
make dev PROJECT=.                # Run the native desktop
make app                          # Build the native macOS bundle or Linux AppImage
make cli                          # Build the standalone CLI
make cli-run PROJECT=.            # Open a project in the installed macOS app
make previews                     # Capture offline native reference scenes
make check                        # Structure, formatting, lint, Rust and Python tests
```

With [Nova](https://github.com/ch55secake/nova) and an Apple Silicon builder,
run `nova make app`, `nova make cli` or `nova make build` from the repository
root. [nova.toml](../nova.toml) brings the signed app, CLI or both back to
their usual paths. Use `nova nix develop -c make check` to run the checks
with the repository's pinned development tools on the builder. For Linux
packaging, use `nova --no-artifacts make app` or specify the desired AppImage
with `--artifact`.

When you need both checks and native previews, use a builder matching your
machine. These commands share one builder slot and Cargo target directory for
the checks and desktop build, then capture locally using the returned binary.
The build includes the workspace test targets to reuse dependencies compiled
with the same features; it does not run the tests a second time.

```sh
nova --compact nix develop -c make check-preview
make previews PREVIEW_ARGS="--binary target/debug/caelum-desktop"
```

Only run the second command after the first succeeds. Nova can seed a fresh
target from a compatible idle worktree on copy-on-write filesystems.

On macOS, set `CAELUM_DEV_BUILDER=nova` to compile `make dev` and `make cli-run`
on your default builder using the pinned Nix toolchain. Use a builder matching
your Mac. Nova retrieves the debug executable; signing, registration, project
selection and launch happen locally. A failed build stops the launch. Use
`make dev CAELUM_DEV_BUILDER=local` to compile locally for one invocation.

Use `cargo run --locked -p caelum-desktop -- --design-fixture` for an offline UI,
or `--evaluation-workload` for the long-history/concurrent-stream fixture. Use
`CAELUM_STATE=/absolute/path/to/isolated/workspace.json` for live development with
separate saved data. On macOS, close the window to keep sessions running; quit
with ⌘Q. On Linux, closing the window quits; Ctrl+Q also quits.

On macOS, `make dev` runs a signed debug `Caelum Dev.app`; the [desktop development
guide](../apps/desktop/README.md#run-and-build) covers its bundle identity and
notification behavior. Use `python3 scripts/dev/macos_app.py --build-only` to
prepare the debug bundle, or pass application arguments after `--` to build and
run it directly.

`cargo test` skips optimization for `caelum-desktop` and `caelum-core` to
shorten rebuilds. Use `cargo test --profile dev` for opt-in performance
measurements that need the development app's optimization settings.

See [contributing](contributing.md), [architecture](architecture.md),
[performance](performance/README.md) and [releasing](releasing.md).
