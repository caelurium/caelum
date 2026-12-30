#!/usr/bin/env bash
# Ubuntu 22.04 GitHub runners, shared by the desktop tests and AppImage builds.
set -euo pipefail

packages=(
    pkg-config libxkbcommon-dev libxkbcommon-x11-dev
    libwayland-dev libfontconfig1-dev libvulkan1 mesa-vulkan-drivers
    libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev dbus-x11 xvfb
    weston xdotool wmctrl xclip xdg-desktop-portal xdg-desktop-portal-gtk
    desktop-file-utils xdg-utils fuse3 squashfs-tools patchelf openbox
)

# APT's socket timeouts do not catch mirrors that keep trickling bytes.
# Share one wall-clock budget across indexes and archives, never across dpkg.
if [[ ${1:-} == fetch ]]; then
    shift
    apt-get -o APT::Update::Error-Mode=any "$@" update
    apt-get "$@" install -y --download-only "${packages[@]}"
    exit 0
fi

options=()
# The two slowest non-stalled Jammy downloads took 90s and 97s (#809).
if ! sudo timeout --kill-after=5s 105s bash "$0" fetch; then
    echo "::warning::Ubuntu download failed or exceeded 105s; retrying with an alternate mirror"
    case "$(dpkg --print-architecture)" in
        amd64) archive=https://archive.ubuntu.com/ubuntu; security=https://security.ubuntu.com/ubuntu ;;
        arm64) archive=https://mirrors.ocf.berkeley.edu/ubuntu-ports; security=$archive ;;
        *) echo "Unsupported Ubuntu architecture" >&2; exit 1 ;;
    esac

    # Leave the runner's sources untouched. Require fresh signed indexes on
    # the alternate mirror before letting APT reuse any completed archives.
    sources=$(mktemp --suffix=.list)
    trap 'rm -f "$sources"' EXIT
    for suite in jammy jammy-updates jammy-backports jammy-security; do
        mirror=$archive
        if [[ $suite == jammy-security ]]; then mirror=$security; fi
        echo "deb [signed-by=/usr/share/keyrings/ubuntu-archive-keyring.gpg] $mirror $suite main restricted universe multiverse"
    done > "$sources"
    options=(-o "Dir::Etc::sourcelist=$sources" -o Dir::Etc::sourceparts=-)
    sudo timeout --kill-after=5s 150s bash "$0" fetch "${options[@]}"
fi

sudo apt-get "${options[@]}" install -y --no-download "${packages[@]}"
