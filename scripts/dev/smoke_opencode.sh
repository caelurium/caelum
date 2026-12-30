#!/usr/bin/env bash
# Run the real OpenCode server against disposable data, without model calls.
set -euo pipefail
command -v opencode >/dev/null || { echo "OpenCode v2 required on PATH" >&2; exit 1; }
home=$(mktemp -d)
trap 'rm -rf "$home"' EXIT
export CAELUM_SMOKE_HOME="$home"
cat > "$home/isolated" <<'EOF'
#!/bin/sh
exec env -i HOME="$CAELUM_SMOKE_HOME" PATH="$PATH" TMPDIR="$CAELUM_SMOKE_HOME" "$@"
EOF
chmod 700 "$home/isolated"
"$home/isolated" opencode --version
cargo test --locked -p caelum-core --config "target.'cfg(unix)'.runner=['$home/isolated']" \
    --lib -- --ignored --exact --test-threads=1 \
    opencode::tests::smoke::real_concurrent_sessions_survive_provider_restart \
    opencode::tests::smoke::real_background_shell_lifecycle_smoke
