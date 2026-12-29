#!/usr/bin/env bash
# Each check owns a temporary home and D-Bus session. Keep the two X servers
# on separate displays so xdotool never targets the other check's window.
set -euo pipefail
[[ $# == 1 && -f "$1" ]] || { echo "Expected one AppImage" >&2; exit 1; }
out="${RUNNER_TEMP:?}/linux-smoke"
mkdir -p "$out"

xvfb-run -a dbus-run-session -- python3 scripts/release/smoke_linux_app.py \
  --image "$1" --backend x11 --output "$out/x11" >"$out/x11.log" 2>&1 &
x11=$!
dbus-run-session -- python3 scripts/release/smoke_linux_app.py \
  --image "$1" --backend wayland --output "$out/wayland" >"$out/wayland.log" 2>&1 &
wayland=$!
# Keep Xvfb from resetting between short-lived X clients and the relaunched app.
xvfb-run -a -n 199 -s "-screen 0 1280x1024x24 -noreset" \
  dbus-run-session -- python3 scripts/release/smoke_update.py \
  --package "$1" >"$out/update.log" 2>&1 &
update=$!

# Collect every result even after an earlier failure.
failed=0
collect() {
  local check=$1
  if ! wait "$2"; then
    echo "::error::AppImage $check smoke test failed"
    failed=1
  fi
  echo "::group::$check"
  cat "$out/$check.log"
  echo "::endgroup::"
}
collect x11 "$x11"
collect wayland "$wayland"
collect update "$update"
exit "$failed"
