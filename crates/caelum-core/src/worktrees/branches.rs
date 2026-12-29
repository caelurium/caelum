use std::{collections::HashSet, path::Path};

use caelum_protocol::{GitWorktree, GitWorktrees};

use super::{
    command::{checked, git, text},
    creation::branch_path,
    WorktreeError,
};

pub(super) struct BranchCatalog {
    pub(super) branches: Vec<String>,
    pub(super) default_base: String,
    pub(super) suggested_branch: String,
}

pub(super) fn discover(
    project: &Path,
    root: &Path,
    storage_directory: &str,
    worktrees: &[GitWorktree],
) -> Result<BranchCatalog, WorktreeError> {
    let output = checked(
        project,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)\t%(refname:short)\t%(symref:short)\t%(upstream:track)",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    let output = text(&output);
    let (refs, remote_base) = parse_branch_refs(&output);
    // for-each-ref omits dangling symrefs. A local branch can still match
    // origin/HEAD before its remote-tracking ref has been fetched.
    let fallback = if remote_base.is_none() && !refs.is_empty() {
        let head = git(
            project,
            &[
                "symbolic-ref",
                "--quiet",
                "--short",
                "refs/remotes/origin/HEAD",
            ],
        )?;
        head.status
            .success()
            .then(|| text(&head.stdout).into_owned())
    } else {
        None
    };
    let remote_base = remote_base.or(fallback.as_deref());
    let has_ref = |base: &&str| refs.iter().any(|r| r.short == *base);
    let default_base = remote_base
        .and_then(|remote| {
            let local = remote.strip_prefix("origin/").unwrap_or(remote);
            [local, remote].into_iter().find(has_ref)
        })
        .or_else(|| {
            ["main", "master", "origin/main", "origin/master"]
                .into_iter()
                .find(has_ref)
        })
        .or_else(|| {
            worktrees
                .iter()
                .find(|entry| Path::new(&entry.path) == root)
                .and_then(|entry| entry.branch.as_deref())
        });
    let default_base = match default_base {
        Some(base) => base.to_owned(),
        None => {
            let head = git(project, &["rev-parse", "--verify", "HEAD"])?;
            if head.status.success() {
                text(&head.stdout).into_owned()
            } else {
                "HEAD".into()
            }
        }
    };
    let merge_target = remote_base
        .into_iter()
        .chain([default_base.as_str()])
        .find(has_ref);
    let merged = match merge_target {
        Some(target) => merged_refs(project, target)?,
        None => Vec::new(),
    };
    let branches =
        filter_live_branches(&refs, &default_base, remote_base, &text(&merged), worktrees);
    let all_locals: HashSet<&str> = refs
        .iter()
        .filter(|r| r.is_local)
        .map(|r| r.short)
        .collect();
    let suggested_branch = next_suggested_branch(
        |branch| all_locals.contains(branch),
        storage_directory,
        worktrees,
    );
    Ok(BranchCatalog {
        branches,
        default_base,
        suggested_branch,
    })
}

pub fn suggested_branch(listing: &GitWorktrees) -> String {
    if let Some(branch) = &listing.suggested_branch {
        return branch.clone();
    }
    next_suggested_branch(
        |branch| listing.branches.iter().any(|b| b == branch),
        &listing.storage_directory,
        &listing.worktrees,
    )
}

fn next_suggested_branch(
    branch_exists: impl Fn(&str) -> bool,
    storage_directory: &str,
    worktrees: &[GitWorktree],
) -> String {
    (1..)
        .map(|n| format!("work/session-{n}"))
        .find(|branch| {
            if branch_exists(branch) {
                return false;
            }
            let destination = branch_path(storage_directory, branch);
            !worktrees
                .iter()
                .any(|tree| Path::new(&tree.path) == destination)
        })
        .unwrap()
}

struct BranchRef<'a> {
    full: &'a str,
    short: &'a str,
    is_local: bool,
    gone: bool,
}

fn parse_branch_refs(output: &str) -> (Vec<BranchRef<'_>>, Option<&str>) {
    let mut remote_base = None;
    let refs = output
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let full = fields.next()?;
            let short = fields.next()?;
            let symref = fields.next().unwrap_or_default();
            let track = fields.next().unwrap_or_default();
            if full == "refs/remotes/origin/HEAD" && !symref.is_empty() {
                remote_base = Some(symref);
            }
            if short.is_empty() || !symref.is_empty() || full.ends_with("/HEAD") {
                return None;
            }
            let is_local = full.starts_with("refs/heads/");
            Some(BranchRef {
                full,
                short,
                is_local,
                gone: is_local && track.contains("gone"),
            })
        })
        .collect();
    (refs, remote_base)
}

fn merged_refs(project: &Path, target: &str) -> Result<Vec<u8>, WorktreeError> {
    let output = git(
        project,
        &[
            "for-each-ref",
            "--merged",
            target,
            "--format=%(refname)",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Ok(Vec::new())
    }
}

fn is_internal_handoff_branch(full_ref: &str) -> bool {
    let branch = full_ref
        .strip_prefix("refs/heads/")
        .or_else(|| remote_branch_name(full_ref))
        .unwrap_or("");
    branch.strip_prefix("caelum/").is_some_and(|token| {
        token.len() >= 8 && token.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
    })
}

fn remote_branch_name(full_ref: &str) -> Option<&str> {
    full_ref
        .strip_prefix("refs/remotes/")
        .and_then(|rest| rest.split_once('/').map(|(_, name)| name))
}

fn filter_live_branches(
    refs: &[BranchRef<'_>],
    default_base: &str,
    remote_base: Option<&str>,
    merged: &str,
    worktrees: &[GitWorktree],
) -> Vec<String> {
    let merged: HashSet<&str> = merged.lines().collect();
    let checked_out: HashSet<&str> = worktrees
        .iter()
        .filter(|tree| tree.available && tree.prunable.is_none())
        .filter_map(|tree| tree.branch.as_deref())
        .collect();
    let keep = |r: &BranchRef<'_>| -> bool {
        if r.short == default_base || remote_base == Some(r.short) {
            return true;
        }
        !r.gone && !merged.contains(r.full) && !is_internal_handoff_branch(r.full)
    };
    let live_locals: HashSet<&str> = refs
        .iter()
        .filter(|r| r.is_local && keep(r))
        .map(|r| r.short)
        .collect();
    let mut branches = Vec::new();
    for r in refs {
        if !keep(r) {
            continue;
        }
        if !r.is_local
            && remote_base != Some(r.short)
            && r.short != default_base
            && remote_branch_name(r.full)
                .is_some_and(|name| live_locals.contains(name) || checked_out.contains(name))
        {
            continue;
        }
        branches.push(r.short.to_owned());
    }
    if let Some(pos) = branches
        .iter()
        .position(|b| b == default_base)
        .filter(|&pos| pos > 0)
    {
        let base = branches.remove(pos);
        branches.insert(0, base);
    }
    branches
}
