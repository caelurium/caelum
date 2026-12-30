#!/usr/bin/env bash
set -euo pipefail

: "${TARGET:?TARGET must be set to the Rust target triple}"
: "${ARCH:?ARCH must be set to the architecture name}"
: "${RELEASE_TAG:?RELEASE_TAG must be set to the release tag}"
: "${RUNNER_TEMP:?RUNNER_TEMP must be set by GitHub Actions}"

version="${RELEASE_TAG#v}"
export MACOSX_DEPLOYMENT_TARGET=13.0
dist="$RUNNER_TEMP/release"
case "$ARCH:$TARGET" in
  aarch64:aarch64-apple-darwin) machine=arm64 ;;
  *) echo "macOS releases require ARCH=aarch64 TARGET=aarch64-apple-darwin" >&2; exit 1 ;;
esac
scratch="$(mktemp -d "$RUNNER_TEMP/caelum-package.XXXXXX")"
mounted=false
updater_build=
cleanup() {
  if [[ -n "$updater_build" ]]; then
    kill "$updater_build" 2>/dev/null || true
    wait "$updater_build" 2>/dev/null || true
  fi
  if [[ "$mounted" == true ]]; then hdiutil detach "$scratch/mount" >/dev/null; fi
  rm -rf "$scratch"
}
trap cleanup EXIT
mkdir -p "$dist" "$scratch/cli" "$scratch/mount" "$scratch/extracted"

verify_binary() {
  test "$(lipo -archs "$1")" = "$machine"
  codesign --verify --strict --verbose=2 "$1"
  codesign --display --verbose=4 "$1" 2>&1 | grep '^Signature=adhoc$' >/dev/null
}
verify_app() {
  local app="$1" executable
  test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")" = "$version"
  test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist")" = "dev.caelum.desktop"
  executable="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$app/Contents/Info.plist")"
  codesign --verify --deep --strict --verbose=2 "$app"
  verify_binary "$app/Contents/MacOS/$executable"
  test "$("$app/Contents/MacOS/$executable" --version)" = "Caelum $version"
  test "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleURLTypes:0:CFBundleURLSchemes:0' "$app/Contents/Info.plist")" = "caelum"
}

create_dmg() {
  local dmg="$1" attempt image_kib
  # Leave room for filesystem overhead: hdiutil's estimate can fill the
  # mounted volume while copying the signed desktop executable.
  image_kib=$(du -sk "$scratch/image" | cut -f1)
  for attempt in 1 2 3; do
    rm -f "$dmg"
    if hdiutil create -ov -volname Caelum -size "$((image_kib / 1024 + 64))m" \
        -srcfolder "$scratch/image" -format UDZO "$dmg"; then
      return 0
    fi
    if [[ "$attempt" == 3 ]]; then
      return 1
    fi
    echo "DMG creation attempt $attempt failed; retrying" >&2
    sleep "$attempt"
  done
}

app_bundle="target/$TARGET/release/bundle/macos/Caelum.app"
bash scripts/release/package_macos_app.sh --with-cli
verify_app "$app_bundle"

# Build the updater harness while verifying the standalone CLI and DMG.
# smoke_update.py still resolves it through Cargo and runs it after the app quits.
cargo test --locked --timings -p caelum-core --lib --no-run &
updater_build=$!

cp "target/$TARGET/release/caelum" "$scratch/cli/caelum"
source scripts/release/macos_libraries.sh
system_libraries "$scratch/cli/caelum"
codesign --force --sign - --timestamp=none "$scratch/cli/caelum"
COPYFILE_DISABLE=1 tar -C "$scratch/cli" -czf "$dist/caelum-cli-v${version}-${TARGET}.tar.gz" caelum
tar -xzf "$dist/caelum-cli-v${version}-${TARGET}.tar.gz" -C "$scratch/extracted"
verify_binary "$scratch/extracted/caelum"
test "$("$scratch/extracted/caelum" --version)" = "caelum $version"
"$scratch/extracted/caelum" --help >/dev/null

mkdir -p "$scratch/image"
ditto "$app_bundle" "$scratch/image/Caelum.app"
ln -s /Applications "$scratch/image/Applications"
dmg="$dist/Caelum-v${version}-${ARCH}.dmg"
create_dmg "$dmg"
python3 scripts/release/verify_dmg.py "$dmg"
hdiutil attach "$dmg" -readonly -nobrowse -mountpoint "$scratch/mount"
mounted=true
verify_app "$scratch/mount/Caelum.app"
diff -qr "$app_bundle" "$scratch/mount/Caelum.app"
python3 scripts/release/smoke_macos_app.py --app "$app_bundle" --cli "$scratch/extracted/caelum"
wait "$updater_build"
updater_build=
python3 scripts/release/smoke_update.py --app "$app_bundle" --package "$dmg"

echo "Verified $ARCH app, DMG, and standalone CLI for $RELEASE_TAG"
