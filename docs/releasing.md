# Releasing Caelum

Merges to `main` trigger automatic patch releases for Apple Silicon Macs,
plus x86_64 and ARM64 Linux desktops. A deliberate version change uses that
version instead. Releases contain one DMG, one macOS CLI archive, two Linux
AppImages and `SHA256SUMS`.

## Signing without an Apple Developer account

Release builds use **ad-hoc signing** (`codesign --sign -`) for the desktop app and CLI. No Apple account, certificate, signing secret, or notarization credential is required. Ad-hoc signatures verify bundle integrity but do not identify an Apple-approved developer; the app is **not notarized**.

After attempting to open the installed app, macOS may require **System Settings → Privacy & Security → Open Anyway**. See [Apple's first-launch instructions](https://support.apple.com/en-us/102445). Release notes include this information and links for each architecture.

## Release flow

1. Prepare an immutable version tag. Ordinary merges create a `chore(release)` version commit updating the Cargo workspace and local lockfile packages. Every crate inherits the workspace version; native bundle metadata is generated from it.
2. Call the same CI workflow used by PRs against that exact release commit: structure, Rust formatting, Clippy, core/CLI/native interaction tests and Python tooling checks. Package jobs run alongside these checks; native macOS preview captures remain PR-only.
3. Within CI, build the ad-hoc-signed app bundle/DMG and CLI archive on a native Apple Silicon runner, plus AppImages on native Ubuntu 22.04 x86_64/ARM64 runners, with locked dependencies. The macOS package job also verifies that the release tag matches the workspace version.
4. Verify signatures, architectures, app metadata, extracted CLI startup and mounted DMG contents. Exercise packaged CLI cold/warm URLs, hidden-window reopening, draft restoration and graceful quit in an isolated workspace.
5. Run Linux desktop Clippy/tests, audit ELF architectures/glibc requirements and exercise packaged X11/Wayland startup, installation and lifecycle. See [Linux verification](linux.md#build-and-verify).
6. After CI succeeds, hand the `release-aarch64` and `release-linux-*` artifacts, installation notes and tagged inventory to Conflux. It checks the tag against the prepared commit, uploads into a **draft**, downloads the files to verify their bytes and publishes only the complete set. The Homebrew job waits for a final check against the tagged layout.
7. When configured, open a separate Homebrew tap update PR.

Main release runs are serialized. GitHub retains only the newest pending run when merges arrive faster than releases finish, so overlapping untagged merges can share a release. A superseded preparation run yields to the newer main workflow rather than silently switching its source tree. Once a version commit/tag exists, retries reuse it. Tags are never moved.

## Automatic version commit setup

The `main` ruleset requires pull requests and status checks. A dedicated GitHub App installation token permits the automated version commit:

1. Create a private GitHub App owned by `caelurium` with **Contents: read and write** permission and install it on `caelurium/caelum`. Webhooks are unnecessary.
2. Store its app ID and private key in Actions secrets `RELEASE_APP_ID` and `RELEASE_APP_PRIVATE_KEY`.
3. Add the app to the `main` ruleset bypass list with **Always allow**.

The workflow limits the installation token to this repository. It uses the normal Actions token for tags to avoid a second tag-triggered release. The original Release run checks and packages the version commit; the bot's main push starts a duplicate Release run that exits without another bump or build. Manual tag recovery uses the Actions token and does not require the app's credentials.

## Publish and recover

Ordinary releases only need a merge to `main`. For a minor/major release, update the root `Cargo.toml` workspace version and refresh `Cargo.lock` in a PR. Direct pushes of matching `vMAJOR.MINOR.PATCH` or prerelease tags are also supported.

For a failed build, partial upload, or missed Homebrew update, run **Actions → Release → Run workflow**, choose the default branch, and supply the **existing** version tag. From the CLI:

```sh
gh workflow run release.yml --ref main -f tag=v0.1.5
```

Recovery validates the remote tag and workspace/lockfile versions before using it. If publication fails, rerun only the failed job to reuse the original CI artifacts. Conflux resumes matching draft uploads and stops on conflicting bytes. Unpublished native releases build with the tagged packaging scripts and current CI. Rebuilding an unpublished pre-cutover web-client tag requires that historical release workflow; already published legacy assets remain recoverable without rebuilding.

Already published releases are verified and reused without rebuilding or replacing assets or checksums; recovery can then retry the Homebrew update. An incomplete or checksum-mismatched published release fails visibly. Publish a new version to correct released binaries. Stable releases use GitHub's semantic-version-aware latest selection; prereleases are marked separately. Intermediate build artifacts are retained for 14 days.

The immutable tag's `scripts/release/asset-layout.json` records Linux desktop support;
tags predating it skip Linux during recovery. `scripts/release/macos-architectures.json`
records Apple Silicon-only releases. Published tags predating it still require all
four historical macOS assets during verification. Unpublished Intel-era tags are
retired: publish a new version instead of rebuilding them. New Linux tags require
both AppImages; the publisher never infers an older layout from missing uploads.

## Homebrew setup

The renderer and templates are already merged in [`ch55secake/homebrew-tap`](https://github.com/ch55secake/homebrew-tap). To enable automated update PRs:

1. Create a fine-grained GitHub token limited to `ch55secake/homebrew-tap` with **Contents: read and write** and **Pull requests: read and write** permissions.
2. Add it directly to this repository's Actions secrets as `HOMEBREW_TAP_TOKEN`.
3. Set the Actions repository variable `HOMEBREW_TAP_UPDATES` to `enabled`.
4. Recover the latest published tag to generate its tap update, or wait for the next release.

Merge the generated tap PR to make the version installable. Publishing a newer stable version automatically closes older version-specific tap PRs and deletes their branches, while preserving equal or newer updates. The formula installs the CLI as `caelum`; the cask installs `Caelum.app` without a second executable link. Homebrew installation has the same first-launch behavior as the DMG. Prereleases do not update the stable tap.

## Local native packaging

```sh
nix develop -c bash scripts/release/package_macos_app.sh
TARGET=aarch64-apple-darwin ARCH=aarch64 RELEASE_TAG=v0.1.13 \
RUNNER_TEMP=/absolute/path/to/output \
nix develop -c bash scripts/release/package_macos_assets.sh
```

Use the current Cargo version, an Apple Silicon host and a pre-created output directory. The app target is
macOS 13; native packaging retains `Caelum.app`, `dev.caelum.desktop`, the icon,
version/revision metadata and `caelum://open?path=…` URL registration. It rejects
non-system dynamic libraries after normalizing the known Nix libiconv dependency.

The asset script builds both binaries in one Cargo invocation so shared dependency
features are resolved and compiled together. The app helper's `--with-cli` option
enables this combined build; `make app` still builds the desktop on its own.
Both paths ask Cargo to validate the current sources and locked dependencies.
The asset script signs both binaries, creates a compressed DMG,
mounts/verifies it and checks extracted CLI startup. Release publication produces:

- `Caelum-v<version>-aarch64.dmg`
- `caelum-cli-v<version>-aarch64-apple-darwin.tar.gz`
- `Caelum-v<version>-aarch64.AppImage` and `Caelum-v<version>-x86_64.AppImage`
- `SHA256SUMS`

For Linux packaging, run `bash scripts/release/package_linux_assets.sh` on the
native Ubuntu 22.04 baseline. `TARGET` selects `x86_64-unknown-linux-gnu` or
`aarch64-unknown-linux-gnu`; `RUNNER_TEMP` selects the output parent. The script
builds only the desktop, audits/copies its runtime libraries and creates a pinned
AppImage. GitHub-hosted standard runners for this public repository are free.

## Install

Once a Caelum package PR has been merged into the tap:

```sh
brew install --cask ch55secake/tap/caelum
brew install ch55secake/tap/caelum-cli
```

For direct installation on Apple Silicon (M-series), download the `aarch64` DMG from the GitHub release and drag **Caelum.app** into **Applications**. Extract the CLI archive and place `caelum` on your `PATH`. Intel Macs can use historical releases, but no new Intel packages are produced.

On Linux, follow the [AppImage installation instructions](linux.md#install-and-update).

Download `SHA256SUMS` beside the selected asset and verify it with:

```sh
shasum -a 256 --ignore-missing -c SHA256SUMS
```
