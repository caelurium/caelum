#!/usr/bin/env bash
set -euo pipefail

# Keep dependency fingerprints compatible with main whenever there is
# something to reuse. A cold PR build never populates the release cache.
cat .cargo/pr-package.toml >> .cargo/config.toml
if [[ ! -d target/"$1"/release/deps ]]; then
  echo 'CARGO_PROFILE_RELEASE_OPT_LEVEL=1' >> "$GITHUB_ENV"
  echo 'CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16' >> "$GITHUB_ENV"
fi
if [[ ! -d target/debug/deps ]]; then
  echo 'CARGO_PROFILE_TEST_OPT_LEVEL=0' >> "$GITHUB_ENV"
fi
