use super::{gh_executable, github_command, Gh, GitHubError};
use crate::{
    application::{paste::snapshot, Attachment, PasteKind},
    remote::native::Access,
};
use serde_json::Value;
use std::{fmt::Write, path::Path, time::Duration};

#[cfg(all(test, unix))]
mod tests;

#[derive(Debug, PartialEq, Eq)]
enum Target {
    Pull(u64),
    Issue(u64),
    Run(u64, Option<u64>),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Link {
    repo: String,
    target: Target,
}

impl Link {
    pub(crate) fn parse(text: &str) -> Option<Self> {
        if text.len() > 2048 || text.contains(char::is_whitespace) {
            return None;
        }
        let path = text
            .strip_prefix("https://github.com/")
            .or_else(|| text.strip_prefix("http://github.com/"))?
            .split(['?', '#'])
            .next()?
            .trim_end_matches('/');
        let mut parts = path.split('/');
        let owner = parts.next()?;
        let repo = parts.next()?;
        for slug in [owner, repo] {
            if slug.is_empty()
                || slug.len() > 100
                || matches!(slug, "." | "..")
                || !slug
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            {
                return None;
            }
        }
        let id = |s: &str| {
            s.parse::<u64>()
                .ok()
                .filter(|n| *n > 0 && s.bytes().all(|b| b.is_ascii_digit()))
        };
        let target = match parts.collect::<Vec<_>>().as_slice() {
            ["pull", n] | ["pull", n, "files" | "commits" | "checks" | "changes", ..] => {
                Target::Pull(id(n)?)
            }
            ["issues", n] => Target::Issue(id(n)?),
            ["actions", "runs", n] => Target::Run(id(n)?, None),
            ["actions", "runs", n, "job" | "jobs", job] => Target::Run(id(n)?, Some(id(job)?)),
            _ => return None,
        };
        Some(Self {
            repo: format!("{owner}/{repo}"),
            target,
        })
    }

    pub(crate) fn kind(&self) -> PasteKind {
        match self.target {
            Target::Pull(_) => PasteKind::PullRequest,
            Target::Issue(_) => PasteKind::Issue,
            Target::Run(..) => PasteKind::Actions,
        }
    }

    pub(crate) fn label(&self) -> String {
        match self.target {
            Target::Pull(n) => format!("PR · {}#{n}", self.repo),
            Target::Issue(n) => format!("Issue · {}#{n}", self.repo),
            Target::Run(n, None) => format!("Actions · {} run #{n}", self.repo),
            Target::Run(_, Some(job)) => format!("Actions · {} job #{job}", self.repo),
        }
    }

    pub(crate) fn fetch(&self, root: &Path, access: Option<&Access>) -> Result<Attachment, String> {
        let result = match access {
            Some(vm) => self.query(vm, root),
            None => self.query(gh_executable(), root),
        };
        result.map_err(|e| e.to_string())
    }

    fn query(&self, gh: &(impl Gh + ?Sized), root: &Path) -> Result<Attachment, GitHubError> {
        let project = gh.project(root)?;
        let root = project.path();
        let repo = format!("github.com/{}", self.repo);
        let mut cmd = github_command(gh, root);
        let path = match self.target {
            Target::Pull(n) | Target::Issue(n) => {
                let pr = matches!(self.target, Target::Pull(_));
                let (noun, fields) = if pr {
                    ("pr", "title,state,body,labels,comments,reviews")
                } else {
                    ("issue", "title,state,body,labels,comments")
                };
                cmd.args([noun, "view", &n.to_string(), "--repo", &repo, "--json", fields, "--jq",
                    ". + {partial: ((.comments | length) > 3 or (.reviews | length) > 3), comments: .comments[-3:], reviews: (.reviews // [])[-3:]}"]);
                format!("{}/{n}", if pr { "pull" } else { "issues" })
            }
            Target::Run(n, job) => {
                cmd.args([
                    "run",
                    "view",
                    &n.to_string(),
                    "--repo",
                    &repo,
                    "--json",
                    "name,status,conclusion,jobs",
                ]);
                match job {
                    Some(job) => format!("actions/runs/{n}/job/{job}"),
                    None => format!("actions/runs/{n}"),
                }
            }
        };
        let data: Value = serde_json::from_slice(&gh.output(cmd, Duration::from_secs(15))?)?;
        let title = data[if matches!(self.target, Target::Run(..)) {
            "name"
        } else {
            "title"
        }]
        .as_str()
        .ok_or_else(|| GitHubError::Command("GitHub returned an incomplete snapshot".into()))?;
        let label = self.label();
        let short_title: String = title
            .lines()
            .next()
            .unwrap_or("")
            .chars()
            .take(96)
            .collect();
        let (body, partial) = match self.target {
            Target::Pull(_) | Target::Issue(_) => discussion(&data),
            Target::Run(run, job) => workflow(gh, root, &repo, run, job, &data)?,
        };
        Ok(snapshot(
            self.kind(),
            format!("{label} · {short_title}"),
            format!(
                "# {label}: {title}\nhttps://github.com/{}/{path}\n\n{body}",
                self.repo
            ),
            partial,
        ))
    }
}

fn discussion(data: &Value) -> (String, bool) {
    let mut md = format!("State: {}\n", field(data, "state"));
    let mut partial = data["partial"].as_bool().unwrap_or(false);
    let labels = items(data, "labels");
    if !labels.is_empty() {
        partial |= labels.len() > 12;
        let names: Vec<_> = labels
            .iter()
            .take(12)
            .filter_map(|v| v["name"].as_str())
            .collect();
        let _ = writeln!(md, "Labels: {}", names.join(", "));
    }
    md.push('\n');
    append(&mut md, field(data, "body"), 4096, &mut partial);
    for (key, heading) in [
        ("comments", "Recent comments"),
        ("reviews", "Recent reviews"),
    ] {
        let notes = items(data, key);
        if !notes.is_empty() {
            let _ = write!(md, "\n\n## {heading}");
        }
        for note in notes {
            let _ = write!(md, "\n@{}", field(&note["author"], "login"));
            if let Some(state) = note["state"].as_str() {
                let _ = write!(md, " {state}");
            }
            md.push_str(": ");
            append(&mut md, field(note, "body"), 1024, &mut partial);
        }
    }
    (md, partial)
}

fn workflow(
    gh: &(impl Gh + ?Sized),
    root: &Path,
    repo: &str,
    run: u64,
    job: Option<u64>,
    data: &Value,
) -> Result<(String, bool), GitHubError> {
    let mut md = format!("Status: {}\n", status(data));
    let mut jobs: Vec<_> = items(data, "jobs")
        .iter()
        .filter(|j| job.is_none() || j["databaseId"].as_u64() == job)
        .collect();
    if job.is_some() && jobs.is_empty() {
        return Err(GitHubError::Command(
            "Job not found in the linked workflow run".into(),
        ));
    }
    jobs.sort_by_key(|j| !failed(j));
    let mut partial = jobs.len() > 12;
    let has_failures = jobs.iter().any(|j| failed(j)) || (job.is_none() && failed(data));
    for j in jobs.into_iter().take(12) {
        let _ = write!(md, "\n- {}: {}", field(j, "name"), status(j));
        for step in items(j, "steps").iter().filter(|s| failed(s)) {
            let _ = write!(
                md,
                "\n  - Step {}: {} ({})",
                step["number"],
                field(step, "name"),
                status(step)
            );
        }
    }
    if has_failures {
        if md.len() > 4096 {
            md.truncate(md.floor_char_boundary(4096));
            partial = true;
        }
        let mut log = github_command(gh, root);
        log.args(["run", "view", "--repo", repo, "--log-failed"]);
        if let Some(job) = job {
            log.args(["--job", &job.to_string()]);
        } else {
            log.arg(run.to_string());
        }
        match gh.output_tail(log, Duration::from_secs(20), 8192) {
            Ok((tail, shortened)) if !tail.is_empty() => {
                partial |= shortened;
                let _ = write!(
                    md,
                    "\n\n## Failed log excerpt\n\n```text\n{}\n```",
                    String::from_utf8_lossy(&tail).trim()
                );
            }
            result => {
                partial = true;
                md.push_str("\n\nFailed logs unavailable");
                if let Err(err) = result {
                    md.push_str(": ");
                    append(&mut md, &err.to_string(), 256, &mut partial);
                }
            }
        }
    }
    Ok((md, partial))
}

fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v[key].as_array().map_or(&[], Vec::as_slice)
}

fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}

fn status(v: &Value) -> &str {
    v["conclusion"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| field(v, "status"))
}

fn failed(v: &Value) -> bool {
    matches!(
        status(v),
        "failure" | "timed_out" | "action_required" | "startup_failure"
    )
}

fn append(out: &mut String, value: &str, max: usize, partial: &mut bool) {
    let value = value.trim();
    let end = value.floor_char_boundary(max);
    out.push_str(&value[..end]);
    if end < value.len() {
        out.push('…');
        *partial = true;
    }
}
