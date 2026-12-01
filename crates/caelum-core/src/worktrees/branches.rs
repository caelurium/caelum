use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

use caelum_protocol::GitWorktree;

use super::{checked, git, slug, text, WorktreeError};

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
    let (refs_output, head, remote_head) = std::thread::scope(|scope| {
        let head = scope.spawn(|| git(project, &["rev-parse", "--verify", "HEAD"]));
        let remote_head = scope.spawn(|| {
            git(
                project,
                &[
                    "symbolic-ref",
                    "--quiet",
                    "--short",
                    "refs/remotes/origin/HEAD",
                ],
            )
        });
        let refs_output = checked(
            project,
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname)\t%(refname:short)\t%(symref)\t%(upstream:track)",
                "refs/heads",
                "refs/remotes",
            ],
        );
        (
            refs_output,
            head.join().expect("worktree HEAD worker panicked"),
            remote_head
                .join()
                .expect("worktree remote HEAD worker panicked"),
        )
    });
    let refs_output = refs_output?;
    let head = head?;
    let remote_head = remote_head?;
    let refs = parse_branch_refs(&refs_output);
    let current_branch = worktrees
        .iter()
        .find(|entry| Path::new(&entry.path) == root)
        .and_then(|entry| entry.branch.clone());
    let remote_base = remote_head
        .status
        .success()
        .then(|| text(&remote_head.stdout));
    let default_base = remote_base
        .as_deref()
        .and_then(|remote| {
            let local = remote.strip_prefix("origin/").unwrap_or(remote);
            [local, remote]
                .into_iter()
                .find(|base| refs.iter().any(|r| r.short == *base))
                .map(str::to_owned)
        })
        .or_else(|| {
            ["main", "master", "origin/main", "origin/master"]
                .into_iter()
                .find(|base| refs.iter().any(|r| r.short == *base))
                .map(str::to_owned)
        })
        .or(current_branch)
        .unwrap_or_else(|| {
            if head.status.success() {
                text(&head.stdout)
            } else {
                "HEAD".into()
            }
        });
    let merge_target = remote_base
        .as_deref()
        .filter(|base| refs.iter().any(|r| r.short == *base))
        .or_else(|| {
            refs.iter()
                .any(|r| r.short == default_base)
                .then_some(default_base.as_str())
        });
    let merged = merge_target
        .map(|target| merged_refs(project, target))
        .transpose()?
        .unwrap_or_default();
    let branches = filter_live_branches(
        &refs,
        &default_base,
        remote_base.as_deref(),
        &merged,
        worktrees,
    );
    let all_locals: HashSet<&str> = refs
        .iter()
        .filter(|r| r.is_local)
        .map(|r| r.short.as_str())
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

pub(super) fn next_suggested_branch(
    branch_exists: impl Fn(&str) -> bool,
    storage_directory: &str,
    worktrees: &[GitWorktree],
) -> String {
    (1..)
        .map(|n| format!("work/session-{n}"))
        .find(|branch| {
            let destination = PathBuf::from(storage_directory).join(slug(branch.trim()));
            !branch_exists(branch)
                && !worktrees
                    .iter()
                    .any(|tree| Path::new(&tree.path) == destination)
        })
        .unwrap()
}

struct BranchRef {
    full: String,
    short: String,
    is_local: bool,
    gone: bool,
}

fn parse_branch_refs(bytes: &[u8]) -> Vec<BranchRef> {
    text(bytes)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split('\t');
            let full = fields.next()?;
            let short = fields.next()?;
            let symref = fields.next().unwrap_or_default();
            let track = fields.next().unwrap_or_default();
            if short.is_empty() || !symref.is_empty() || full.ends_with("/HEAD") {
                return None;
            }
            let is_local = full.starts_with("refs/heads/");
            Some(BranchRef {
                full: full.to_owned(),
                short: short.to_owned(),
                is_local,
                gone: is_local && track.contains("gone"),
            })
        })
        .collect()
}

fn merged_refs(project: &Path, target: &str) -> Result<HashSet<String>, WorktreeError> {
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
    if !output.status.success() {
        return Ok(HashSet::new());
    }
    Ok(text(&output.stdout).lines().map(str::to_owned).collect())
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
    refs: &[BranchRef],
    default_base: &str,
    remote_base: Option<&str>,
    merged: &HashSet<String>,
    worktrees: &[GitWorktree],
) -> Vec<String> {
    let checked_out: HashSet<&str> = worktrees
        .iter()
        .filter(|tree| tree.available && tree.prunable.is_none())
        .filter_map(|tree| tree.branch.as_deref())
        .collect();
    let keep = |r: &BranchRef| -> bool {
        if r.short == default_base || remote_base == Some(r.short.as_str()) {
            return true;
        }
        !r.gone && !merged.contains(&r.full) && !is_internal_handoff_branch(&r.full)
    };
    let live_locals: HashSet<&str> = refs
        .iter()
        .filter(|r| r.is_local && keep(r))
        .map(|r| r.short.as_str())
        .collect();
    let mut branches = Vec::new();
    for r in refs {
        if !keep(r) {
            continue;
        }
        if !r.is_local
            && remote_base != Some(r.short.as_str())
            && r.short != default_base
            && remote_branch_name(&r.full)
                .is_some_and(|name| live_locals.contains(name) || checked_out.contains(name))
        {
            continue;
        }
        branches.push(r.short.clone());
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
