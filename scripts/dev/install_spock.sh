#!/usr/bin/env bash
set -euo pipefail

SPOCK_VERSION="v0.13.0"
DEST_DIR="${1:-${RUNNER_TEMP:-/tmp}/spock-bin}"

os="$(uname -s)"
arch="$(uname -m)"

case "${os}:${arch}" in
  Linux:x86_64)
    asset="spock-x86_64-unknown-linux-musl.tar.gz"
    sha256="39376294f2be3d9941abfba63be657b356c8475687f0330fe99413e66aaba8d2"
    ;;
  Linux:aarch64|Linux:arm64)
    asset="spock-aarch64-unknown-linux-musl.tar.gz"
    sha256="4bd6b9387ee45ecf392688ae3e8c53a33c140908ea7500fce2d76a7cf4d5bee4"
    ;;
  Darwin:arm64|Darwin:aarch64)
    asset="spock-aarch64-apple-darwin.tar.gz"
    sha256="f3f295a930289638637a91cd6870f14bbe94c718957e8858905cc8a118b4f147"
    ;;
  Darwin:x86_64)
    asset="spock-x86_64-apple-darwin.tar.gz"
    sha256="4c83ce3391c78ccb37fcb3a07e40a8b8454c0eaa4f988c0c6408d38e874af93e"
    ;;
  *)
    echo "Unsupported platform for prebuilt spock: ${os}:${arch}" >&2
    exit 1
    ;;
esac

mkdir -p "${DEST_DIR}"
archive="${DEST_DIR}/${asset}"
url="https://github.com/leostera/spock/releases/download/${SPOCK_VERSION}/${asset}"

curl -fsSL "${url}" -o "${archive}"

if command -v sha256sum >/dev/null 2>&1; then
  echo "${sha256}  ${archive}" | sha256sum -c - >/dev/null
else
  echo "${sha256}  ${archive}" | shasum -a 256 -c - >/dev/null
fi

tar -xzf "${archive}" -C "${DEST_DIR}"
rm -f "${archive}"
chmod +x "${DEST_DIR}/spock"
"${DEST_DIR}/spock" --version
