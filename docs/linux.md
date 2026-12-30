# Linux desktop

Caelum ships native **x86_64** (Intel/AMD) and **aarch64** (ARM64) AppImages.
Builds target **glibc 2.35 or newer** (Ubuntu 22.04 baseline), with X11 or Wayland
and a Vulkan-capable graphics driver. A desktop D-Bus session is required.
File and folder dialogs require `xdg-desktop-portal` and a backend for your desktop,
such as GTK, GNOME or KDE. Notifications use `org.freedesktop.Notifications`.

## Install and update

Run `uname -m` to find your architecture (`x86_64` or `aarch64`). Download
the matching AppImage and `SHA256SUMS` from the [latest release](https://github.com/caelurium/caelum/releases/latest)
into an empty folder. Open a terminal there and verify the download:

```sh
sha256sum --ignore-missing -c SHA256SUMS
```

Check that the AppImage filename is followed by `OK` before continuing.
With only that one AppImage in the folder, run:

```sh
chmod +x Caelum-*-"$(uname -m)".AppImage
./Caelum-*-"$(uname -m)".AppImage --install
```

`--install` copies the app to
`${XDG_DATA_HOME:-$HOME/.local/share}/caelum/Caelum.AppImage`, installs its icon and
application-menu entry, and registers `caelum://` project links for your user.
It requires `xdg-mime` (the `xdg-utils` package) and `update-desktop-database`
(`desktop-file-utils`). Launch the installed app, then use **Settings → About →
Check for updates** to download, verify, install and restart in-app. You can also
re-run `--install` with a newer download. See [updates and recovery](updates.md).

The AppImage can also launch directly. If FUSE is unavailable, use:

```sh
./Caelum-*-"$(uname -m)".AppImage --appimage-extract-and-run
```

Add `--install` to that command to install without FUSE. To launch an installed
image without FUSE, set `APPIMAGE_EXTRACT_AND_RUN=1` in your desktop session.

Install and authenticate [Codex](codex.md) or [OpenCode](opencode.md) for live
sessions, and `gh` for GitHub operations. These tools must be visible on the
desktop session's `PATH`, which can differ from an interactive shell's `PATH`.

## Desktop behaviour

- Ctrl replaces Command in shortcuts. Ctrl+, opens Settings; Ctrl+O opens a
  project; Ctrl+W closes the active split or tab, or the window when neither
  is active; Ctrl+Q quits.
- Closing the last window quits, stops owned providers and saves drafts.
- Repeated launches and project links activate the existing workspace. Separate
  `CAELUM_STATE` profiles have independent D-Bus identities and persistence locks.
- Notification clicks select the originating project/provider/session while the
  app is running. Notifications are requested only when there is work to deliver.

## Build and verify

Install the Ubuntu packages listed by the
[Linux workflow](../.github/workflows/linux-desktop.yml), or use `nix develop`.
The [development commands](development.md#commands) cover running and checking the
app; `make check` wraps desktop tests in `dbus-run-session`. On Linux,
`nix develop -c make check` supplies the session bus configuration, OpenSSH
and Mesa's software Vulkan driver for headless testing. Set `VK_DRIVER_FILES`
or `VK_ICD_FILENAMES` to test a specific driver.

AppImages are packaged on native Ubuntu 22.04 runners with locked Cargo
dependencies. `make app` on that baseline runs the same
[packaging script](../scripts/release/package_linux_assets.sh) locally. The
[AppImage tooling](../scripts/release/linux_appimage.py) audits glibc and Nix-store
linkage, gives bundled libraries relative ELF RUNPATHs, includes distribution
notices and pins its appimagetool download by checksum with inherited update and
signature metadata cleared. The host supplies glibc and its Vulkan/graphics stack.

CI runs desktop Clippy and tests on both architectures for non-documentation PRs.
Packaging PRs and releases run X11, Wayland and update checks concurrently on
each built AppImage, with separate D-Bus sessions and isolated workspaces.
Each display backend reuses one extraction for static snapshots and launches
the actual AppImage under Xvfb/Openbox or headless Weston with Mesa software Vulkan; see
[linux-desktop.yml](../.github/workflows/linux-desktop.yml), the
[X11/Wayland smoke](../scripts/release/smoke_linux_app.py) and the
[update smoke](../scripts/release/smoke_update.py) for the matrix and evidence.
Hardware-driver behaviour still depends on the host GPU.

The update smoke check downloads a real AppImage from a local server, verifies its
checksum, atomically replaces an isolated installation, relaunches the native app
and checks startup acknowledgment, drafts, attachments and queued prompts.
