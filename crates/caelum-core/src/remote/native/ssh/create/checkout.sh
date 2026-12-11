set -eu
leaf=$1
branch=${2:-}
tip=${3:-}
mode=${4:-check}
umask 077

# Don't let the account's shell environment or Git configuration redirect
# operations on the staging checkout to another repository.
unset CDPATH
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY
unset GIT_ALTERNATE_OBJECT_DIRECTORIES GIT_COMMON_DIR GIT_NAMESPACE
unset GIT_CONFIG GIT_CONFIG_PARAMETERS GIT_PREFIX GIT_TEMPLATE_DIR
GIT_CONFIG_NOSYSTEM=1
GIT_CONFIG_GLOBAL=/dev/null
GIT_CONFIG_COUNT=0
GIT_ATTR_NOSYSTEM=1
GIT_TERMINAL_PROMPT=0
GIT_OPTIONAL_LOCKS=0
export GIT_CONFIG_NOSYSTEM GIT_CONFIG_GLOBAL GIT_CONFIG_COUNT
export GIT_ATTR_NOSYSTEM GIT_TERMINAL_PROMPT GIT_OPTIONAL_LOCKS

fail() {
    printf '%s\n' "$1" >&2
    exit 1
}

[ -n "${HOME:-}" ] || fail "The SSH account has no home directory."
cd -P -- "$HOME" || fail "The SSH account home directory is not reachable."
home=$(pwd -P)
[ "$home" != / ] || fail "The SSH account home directory is not a user directory."
# Global attributes are read independently of GIT_CONFIG_GLOBAL. Keep the
# repository's own .gitattributes, without applying account-wide conversions.
unset HOME XDG_CONFIG_HOME
command -v git >/dev/null 2>&1 || fail "Git is unavailable on the SSH host. Install Git for this account or add it to the non-interactive PATH."

verify_root() {
    physical=$(cd -P -- "$1" && pwd -P) || fail "Could not resolve the Git checkout at $2."
    top=$(git -C "$1" rev-parse --show-toplevel) || fail "Could not verify the Git checkout at $2."
    if [ "$physical" != "$2" ] || [ "$top" != "$2" ]; then
        fail "The checkout at $2 is not its exact physical Git top-level."
    fi
}

# Verify only a Caelum-owned checkout with a real .git directory and its exact
# physical Git top-level. Any other existing path is foreign and left alone.
check_existing() {
    if [ -L "$leaf" ]; then
        fail "The checkout path is a symbolic link: $final."
    fi
    if [ ! -e "$leaf" ]; then
        return 1
    fi
    if [ ! -d "$leaf" ]; then
        fail "The checkout path is occupied by a file: $final."
    fi
    marker="$leaf/.git/caelum-checkout"
    if [ -L "$leaf/.git" ] || [ ! -d "$leaf/.git" ] || [ -L "$marker" ] || [ ! -f "$marker" ] ||
        ! printf '%s\n' "$leaf" | cmp -s - "$marker"; then
        fail "The checkout path is occupied by a folder Caelum does not own: $final."
    fi
    verify_root "$leaf" "$final"
    # A build has already been given a create plan. A competing publisher
    # must match that seed; ordinary reopen accepts the user's newer work.
    if [ "$mode" = build ]; then
        published_ref=$(git -C "$leaf" symbolic-ref --quiet HEAD) ||
            [ "$?" = 1 ] || fail "Could not verify the branch at $final."
        published_tip=$(git -C "$leaf" rev-parse --verify --quiet HEAD) ||
            [ "$?" = 1 ] || fail "Could not verify the commit at $final."
        if [ "$published_ref" != "${branch:+refs/heads/$branch}" ] || [ "$published_tip" != "$tip" ]; then
            fail "A different branch or commit was published at $final. Reopen the checkout to use the existing work."
        fi
    fi
}

# Enter one component from the already verified physical cwd. A symlink or
# file is an error; mkdir never follows one into another folder.
enter_component() {
    component=$1
    expected=$2
    if [ -L "$component" ] || { [ -e "$component" ] && [ ! -d "$component" ]; }; then
        fail "The checkout parent is not a folder Caelum can use: $expected."
    fi
    if [ ! -d "$component" ]; then
        mkdir -m 700 -- "$component" 2>/dev/null || true
    fi
    if [ -L "$component" ] || [ ! -d "$component" ]; then
        fail "Could not create the checkout parent: $expected."
    fi
    cd -P -- "$component" || fail "The checkout parent is not reachable: $expected."
    actual=$(pwd -P) || fail "The checkout parent is not reachable: $expected."
    if [ "$actual" != "$expected" ]; then
        fail "The checkout parent resolves outside the SSH home: $expected."
    fi
}

parent="$home/.caelum/checkouts"
final="$parent/$leaf"
enter_component .caelum "$home/.caelum"
enter_component checkouts "$parent"

if check_existing; then
    if [ "$mode" = check ]; then
        printf 'reuse\n'
    fi
    printf '%s\n' "$final"
    exit 0
fi
if [ "$mode" = check ]; then
    printf 'create\n%s\n' "$final"
    exit 0
fi

if [ -n "$branch" ]; then
    git check-ref-format --branch "$branch" >/dev/null 2>&1 || {
        fail "The local branch name is not valid for a Git checkout."
    }
fi

stage=$(mktemp -d -- ".stage.XXXXXX") || fail "Could not create the private checkout staging folder."
trap 'rm -rf -- "$stage"' EXIT
trap 'exit 1' HUP INT TERM
checkout="$stage/$leaf"
case "${#tip}" in
    0|40) object_format=sha1 ;;
    64) object_format=sha256 ;;
    *) fail "The prepared Git history has an unsupported object ID." ;;
esac
GIT_DEFAULT_HASH=$object_format git init --quiet --template= -- "$checkout" || fail "Could not initialize the staged Git checkout."
verify_root "$checkout" "$parent/$checkout"

if [ -n "$tip" ]; then
    cat > "$stage/seed.bundle" || fail "Could not read the prepared Git history."
    # SHA-1-only versions of Git may not understand --show-object-format.
    if [ "$object_format" = sha256 ] && [ "$(git -C "$checkout" rev-parse --show-object-format)" != sha256 ]; then
        fail "The SSH host's Git cannot create a $object_format checkout."
    fi
    GIT_ALLOW_PROTOCOL=file git -C "$checkout" fetch --quiet --no-tags -- ../seed.bundle HEAD || {
        fail "Could not import the prepared Git history."
    }
    if [ "$(git -C "$checkout" rev-parse --verify FETCH_HEAD)" != "$tip" ]; then
        fail "The prepared Git history does not match the selected commit."
    fi
    if [ -n "$branch" ]; then
        git -C "$checkout" checkout --quiet -b "$branch" "$tip" || fail "Could not check out the prepared Git branch."
    else
        git -C "$checkout" checkout --quiet --detach "$tip" || {
            fail "Could not check out the prepared Git commit."
        }
    fi
    if [ "$(git -C "$checkout" rev-parse --verify HEAD)" != "$tip" ]; then
        fail "The staged Git checkout is not at the prepared commit."
    fi
elif [ -n "$branch" ]; then
    git -C "$checkout" symbolic-ref HEAD "refs/heads/$branch" || fail "Could not select the prepared Git branch."
fi

verify_root "$checkout" "$parent/$checkout"
if ! remotes=$(git -C "$checkout" remote); then
    fail "Could not inspect the staged Git checkout."
fi
if [ -n "$remotes" ]; then
    fail "The staged Git checkout has an unexpected remote."
fi
printf '%s\n' "$leaf" > "$checkout/.git/caelum-checkout" || {
    fail "Could not mark the staged Git checkout."
}

physical=$(pwd -P) || fail "The checkout parent is not reachable: $parent."
if [ "$physical" != "$parent" ]; then
    fail "The checkout parent resolves outside the SSH home: $parent."
fi
# Move to the already verified parent, never inside an existing leaf. Some
# versions of mv return an error when a competing creator wins this race.
if ! mv -n -- "$checkout" . && [ ! -e "$leaf" ] && [ ! -L "$leaf" ]; then
    fail "Could not publish the staged checkout at $final."
fi

# The move may have been skipped because another creator won, or may have won.
# Only the exact Caelum-owned root at the fixed leaf is accepted; a foreign path
# is left untouched.
if check_existing; then
    printf '%s\n' "$final"
    exit 0
fi
fail "The checkout disappeared before it could be verified: $final."
