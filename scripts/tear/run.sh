#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
case "$(uname -sm)" in
  'Darwin arm64')
    platform=aarch64-apple-darwin
    hash=fb77325173b8660bb5395e0dea41222d4b065c109d0e385e145f91c048af360e ;;
  'Darwin x86_64')
    platform=x86_64-apple-darwin
    hash=bd28ca5254b98a05b10454ac2cc35d3f8e2d5e43f2eb50906043ae8118cb5f21 ;;
  'Linux x86_64')
    platform=x86_64-unknown-linux-gnu
    hash=2f1b9d104b7f88c412cfd1c900f65d94dfa3154814ec979ac7695ab4a194b6d5 ;;
  'Linux aarch64')
    platform=aarch64-unknown-linux-gnu
    hash=20a3588fab7c0e3e7740ffb08b88a49902ff68df087960b075f24532c9f1f220 ;;
  *) echo "Unsupported Tear platform: $(uname -sm)" >&2; exit 1 ;;
esac

dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
name=tear-0.4.0-$platform
curl -fsSL "https://github.com/anomalyco/tear/releases/download/v0.4.0/$name.tar.gz" -o "$dir/tear.tar.gz"
if command -v sha256sum >/dev/null; then
  echo "$hash  $dir/tear.tar.gz" | sha256sum -c -
else
  echo "$hash  $dir/tear.tar.gz" | shasum -a 256 -c -
fi
tar xzf "$dir/tear.tar.gz" -C "$dir"
cargo build --target-dir target
"$dir/$name/tear" test --host target/debug/caelum-tear "$@"
