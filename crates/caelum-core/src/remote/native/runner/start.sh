set -eu
# Non-interactive SSH may find a system v1 before a user-installed v2.
PATH="$PATH:$HOME/.opencode/bin:$HOME/.local/bin:$HOME/.nix-profile/bin"
PATH="$PATH:$HOME/.npm-global/bin:$HOME/.volta/bin:$HOME/.bun/bin:$HOME/.local/share/mise/shims:$HOME/.asdf/shims"
if [ -n "${USER:-}" ]; then
    PATH="$PATH:/etc/profiles/per-user/$USER/bin"
fi
PATH="$PATH:/opt/homebrew/bin:/usr/local/bin:/run/current-system/sw/bin"
for dir in "$HOME"/.nvm/versions/node/*/bin; do
    [ ! -d "$dir" ] || PATH="$PATH:$dir"
done
export PATH

status=127
set -f
IFS=:
for dir in $PATH; do
    case "$dir" in /*) ;; *) continue ;; esac
    bin="$dir/opencode"
    [ -f "$bin" ] && [ -x "$bin" ] || continue
    version=$(PATH="$dir:$PATH" "$bin" --version) || continue
    case "$version" in
        "opencode v2."*|v2.*|2.*) PATH="$dir:$PATH" exec "$bin" service start ;;
        "opencode v1."*|v1.*|1.*) status=126 ;;
    esac
done
exit "$status"
