set -eu
unset CDPATH GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE
export GIT_TERMINAL_PROMPT=0
root=$1
action=$2
cd -P -- "$root"
test "$PWD" = "$root" && test "$(git rev-parse --show-toplevel)" = "$root" || exit 1

if [ "$action" != list ]; then
    branch=$3
    git check-ref-format "refs/heads/$branch" && test "$(git check-ref-format --branch "$branch")" = "$branch" || {
        echo "Invalid Git branch." >&2
        exit 1
    }
fi
if [ "$action" = switch ]; then
    if git show-ref --verify --quiet "refs/heads/$branch"; then
        exec git switch --quiet --no-guess -- "$branch"
    fi
    git show-ref --verify --quiet "refs/remotes/$branch"
    exec git switch --quiet --track -- "$branch"
fi

# Every linked worktree of this repository shares the same storage directory.
common=$(git rev-parse --git-common-dir)
common=$(cd -P -- "$common" && pwd -P)
key=$(printf '%s' "$common" | git hash-object --stdin)
home=$(cd -P -- "${HOME:?}" && pwd -P)
test "$home" != /
parent="$home/.caelum/worktrees/ssh-$key"
if [ "$action" = list ]; then
    git rev-parse --verify --quiet HEAD >/dev/null || exit 0
    printf '%s\0' "$parent"
    exec git for-each-ref --sort=-committerdate --format='%(refname)%00%(worktreepath)' refs/heads refs/remotes
fi

base=$4
leaf=$5
revision=$(worktree_revision "$base")
umask 077
cd -P -- "$home"
for part in .caelum worktrees "ssh-$key"; do
    test ! -L "$part" || exit 1
    # Two independent launches can initialize this shared parent together.
    test -d "$part" || mkdir -p -- "$part"
    test ! -L "$part" || exit 1
    cd -P -- "$part"
done
test "$PWD" = "$parent"
if [ -e "$leaf" ] || [ -L "$leaf" ]; then
    echo "The worktree destination already exists: $parent/$leaf" >&2
    exit 1
fi
path="$parent/$leaf"
git -C "$root" worktree add --quiet -b "$branch" -- "$path" "$revision" >/dev/null
test "$(git -C "$path" rev-parse --show-toplevel)" = "$path"
printf '%s' "$path"
