//! Inspect personal Git roots before registering a Desktop provider lane. Never
//! use the managed-checkout recovery path here: a missing repo must stay missing.
use super::{start_master, Access, Login};
use crate::remote::{shell::quote_args, valid_root, SshMachine};
use std::collections::{BTreeMap, BTreeSet};

pub struct SshWorktree {
    pub path: String,
    pub branch: Option<String>,
    pub available: bool,
}

const ENV: &str = r#"unset CDPATH GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_INDEX_FILE
export GIT_TERMINAL_PROMPT=0 GIT_OPTIONAL_LOCKS=0
"#;

// Use Git's NUL-delimited format: a newline in a path or lock reason must
// never be interpreted as a second worktree. Do not walk the user's home.
const DISCOVER: &str = r#"
for root in "$@" "$HOME"/.caelum/checkouts/*; do
    test -d "$root" || continue
    top=$(git -C "$root" rev-parse --show-toplevel 2>/dev/null) || continue
    test "$top" = "$(cd -P -- "$root" && pwd -P)" || continue
    git -C "$top" worktree list --porcelain -z || exit 1
done
"#;

const INSPECT: &str = r#"
for root do
    top=$(git -C "$root" rev-parse --show-toplevel 2>/dev/null) || top=
    if test -n "$top" && test "$top" = "$(cd -P -- "$root" && pwd -P)" &&
       branch=$(git -C "$top" branch --show-current 2>/dev/null); then
        printf '%s\0%s\0' "$top" "$branch"
    else
        printf '\0\0'
    fi
done
"#;

async fn run(access: &Access, paths: &BTreeSet<String>, script: &str) -> Result<String, String> {
    let args = quote_args(paths.iter().map(String::as_str)).to_string();
    if args.len() > 96 * 1024 {
        return Err("Too many SSH worktrees. Specify one absolute checkout path.".into());
    }
    let script = format!("{ENV}set -- {args}\n{script}");
    let bytes = access.run(&script, 4 * 1024 * 1024, &[0]).await?;
    String::from_utf8(bytes).map_err(|_| "Invalid UTF-8 in SSH worktree paths.".into())
}

impl Access {
    /// Recheck every root over the primary checkout's authenticated connection
    /// immediately before admission. Never resolve remote paths on the desktop.
    pub(crate) fn verify_project_roots(&self, paths: BTreeSet<String>) -> Result<(), String> {
        if !paths.contains(&self.root) {
            return Err(
                "The primary checkout must match the authenticated remote connection.".into(),
            );
        }
        let data = self.io.block_on(run(self, &paths, INSPECT))?;
        let mut fields = data.split_terminator('\0');
        for path in paths {
            if fields.next() != Some(path.as_str()) || fields.next().is_none() {
                return Err(format!("Missing or changed SSH Git checkout: {path}"));
            }
        }
        if fields.next().is_some() {
            return Err("Unexpected SSH worktree response.".into());
        }
        Ok(())
    }
}

/// Discovery includes saved roots, managed repositories and their linked
/// worktrees. An explicit path inspects only that root, including custom repos.
pub async fn inspect_ssh_worktrees(
    machine: &SshMachine,
    mut paths: BTreeSet<String>,
    discover: bool,
) -> Result<Vec<SshWorktree>, String> {
    machine.validate()?;
    if paths.iter().any(|p| !valid_root(p)) {
        return Err("Use an absolute SSH Git checkout path without . or .. components.".into());
    }
    let tunnel = start_master(Login::Personal(machine), "").await?;
    if discover {
        let list = run(&tunnel.access, &paths, DISCOVER).await?;
        paths.extend(
            list.split('\0')
                .filter_map(|field| field.strip_prefix("worktree "))
                .filter(|p| valid_root(p))
                .map(str::to_owned),
        );
    }
    let data = run(&tunnel.access, &paths, INSPECT).await?;
    let mut fields = data.split_terminator('\0');
    let mut rows = BTreeMap::new();
    for requested in paths {
        let path = fields.next().ok_or("Incomplete SSH worktree response.")?;
        let branch = fields.next().ok_or("Missing SSH branch response.")?;
        let available = !path.is_empty();
        if available && !valid_root(path) {
            return Err("Invalid SSH checkout root.".into());
        }
        let path = if available {
            path.to_owned()
        } else {
            requested
        };
        rows.insert(
            path.clone(),
            SshWorktree {
                path,
                branch: (!branch.is_empty()).then(|| branch.into()),
                available,
            },
        );
    }
    if fields.next().is_some() {
        return Err("Unexpected SSH worktree response.".into());
    }
    Ok(rows.into_values().collect())
}

/// Explicit creation uses the same base resolution, branch checks and
/// machine-owned storage directory as the Desktop worktree picker.
pub async fn add_ssh_worktree(
    machine: &SshMachine,
    root: &str,
    base: &str,
    branch: &str,
) -> Result<SshWorktree, String> {
    machine.validate()?;
    if !valid_root(root) {
        return Err("Use an absolute SSH Git checkout path.".into());
    }
    let tunnel = start_master(Login::Personal(machine), root).await?;
    let path = tunnel.access.add_worktree(base, branch).await?;
    Ok(SshWorktree {
        path,
        branch: Some(branch.into()),
        available: true,
    })
}
