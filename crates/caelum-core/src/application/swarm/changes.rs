use super::Changes;
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

use crate::remote::native::Access;

impl super::PoolReview {
    pub(crate) fn finish(&mut self, setup: &super::Setup) -> super::Review {
        let mut all = Changes::default();
        for (project, result) in std::mem::take(&mut self.completed) {
            let name = setup
                .pool
                .iter()
                .find(|r| r.project == project)
                .map_or(project.as_str(), |r| r.name.as_str());
            let c = match result {
                Ok(c) => c,
                Err(e) => {
                    all.conflicts.push(format!("{name}: diff unavailable: {e}"));
                    continue;
                }
            };
            for (path, slots) in c.paths {
                let previous = all.paths.entry(path.clone()).or_default();
                if !previous.is_empty() {
                    let authors = previous
                        .iter()
                        .chain(&slots)
                        .map(|&n| {
                            format!(
                                "{} #{:02}",
                                setup.placement(n).map_or("Worker", |r| r.name.as_str()),
                                n + 1
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    all.conflicts.push(format!("{path}: overlapping edits by {authors}. Compare the runner patches before integrating."));
                }
                previous.extend(slots);
            }
            let slots = c.contributors.iter().map(|(n, _)| *n).collect();
            all.contributors.extend(c.contributors);
            all.conflicts
                .extend(c.conflicts.into_iter().map(|e| format!("{name}: {e}")));
            if !c.patch.is_empty() {
                all.patch.push_str(&format!("\n# {name}\n{}", c.patch));
            }
            all.truncated |= c.truncated;
            all.runners.push(super::RunnerDiff {
                project: project.clone(),
                name: name.into(),
                slots,
                patch: c.patch,
            });
            const LIMIT: usize = 256 * 1024;
            if all.patch.len() > LIMIT {
                all.patch.truncate(all.patch.floor_char_boundary(LIMIT));
                all.truncated = true;
            }
        }
        all.contributors.sort_unstable();
        if all.runners.is_empty() {
            super::Review::Failed(all.conflicts.join("\n"))
        } else {
            super::Review::Loaded(all)
        }
    }
}

fn command(vm: Option<&Access>, path: &str, args: &[&str]) -> Result<Command, String> {
    if let Some(vm) = vm {
        return vm.swarm_git(path, args, None);
    }
    let mut cmd = Command::new("git");
    cmd.current_dir(path)
        .args([
            "-c",
            "user.name=Caelum",
            "-c",
            "user.email=swarm@example.invalid",
        ])
        .env_remove("GIT_INDEX_FILE");
    cmd.args(args);
    Ok(cmd)
}

pub(super) fn git(path: &str, args: &[&str]) -> Result<String, String> {
    read(None, path, args)
}

pub(super) fn read(vm: Option<&Access>, path: &str, args: &[&str]) -> Result<String, String> {
    let out = command(vm, path, args)?
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        let message = String::from_utf8_lossy(&out.stderr);
        return Err(if message.trim().is_empty() {
            format!("Git {} failed ({}).", args[0], out.status)
        } else {
            message.trim().to_owned()
        });
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
}

#[cfg(test)]
pub(super) fn review(
    project: &str,
    base: &str,
    writers: &[(usize, String, String)],
) -> Result<Changes, String> {
    review_on(None, project, base, writers)
}

pub(super) fn review_on(
    vm: Option<&Access>,
    project: &str,
    base: &str,
    writers: &[(usize, String, String)],
) -> Result<Changes, String> {
    if !matches!(base.len(), 40 | 64) || !base.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Invalid swarm base commit".into());
    }
    let git = |p: &str, args: &[&str]| read(vm, p, args);
    let common = |p: &str| {
        git(
            p,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )
    };
    let repo = common(project)?;
    let mut tip = base.to_owned();
    let mut changes = Changes::default();
    for (slot, path, branch) in writers {
        if common(path)? != repo || git(path, &["branch", "--show-current"])? != *branch {
            return Err(format!(
                "Worker {}’s checkout or branch changed. Open its session to inspect it.",
                slot + 1
            ));
        }
        let root = git(path, &["rev-parse", "--show-toplevel"])?;
        let tree = match vm {
            Some(vm) => vm.worker_tree(&root)?,
            None => crate::checkpoints::write_working_tree(Path::new(&root))?,
        };
        let names = git(project, &["diff", "--name-only", "-z", base, &tree])?;
        let count = names.split('\0').filter(|s| !s.is_empty()).count();
        for name in names.split('\0').filter(|s| !s.is_empty()) {
            changes
                .paths
                .entry(name.to_owned())
                .or_default()
                .push(*slot);
        }
        changes.contributors.push((*slot, count));
        if count == 0 {
            continue;
        }
        let worker = git(
            project,
            &[
                "commit-tree",
                &tree,
                "-p",
                base,
                "-m",
                "Swarm worker snapshot",
            ],
        )?;
        let out = command(vm, project, &["merge-tree", "--write-tree", &tip, &worker])?
            .output()
            .map_err(|e| e.to_string())?;
        if out.status.code() == Some(1) {
            let detail = String::from_utf8_lossy(&out.stdout);
            changes.conflicts.push(format!(
                "Worker {} · {}",
                slot + 1,
                detail
                    .lines()
                    .filter(|l| l.starts_with("CONFLICT"))
                    .take(12)
                    .collect::<Vec<_>>()
                    .join("; ")
            ));
            continue;
        }
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).trim().into());
        }
        let merged = String::from_utf8_lossy(&out.stdout);
        tip = git(
            project,
            &[
                "commit-tree",
                merged.trim(),
                "-p",
                &tip,
                "-p",
                &worker,
                "-m",
                "Swarm review snapshot",
            ],
        )?;
    }
    let mut child = command(
        vm,
        project,
        &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            base,
            &tip,
        ],
    )?
    .stdout(Stdio::piped())
    .stderr(Stdio::null())
    .spawn()
    .map_err(|e| e.to_string())?;
    const LIMIT: usize = 256 * 1024;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut bytes);
    changes.truncated = bytes.len() > LIMIT;
    if changes.truncated || read.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    read.map_err(|e| e.to_string())?;
    if !status.success() && !changes.truncated {
        return Err("Could not read combined Git diff.".into());
    }
    bytes.truncate(LIMIT);
    changes.patch = String::from_utf8_lossy(&bytes).into_owned();
    Ok(changes)
}
