use std::{path::Path, time::Duration};

use serde::Deserialize;

use super::{gh_executable, github_command, validate_head, Gh, GitHubError};

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorktreePullRequestState {
    Open,
    Merged,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorktreePullRequest {
    pub number: u64,
    pub state: WorktreePullRequestState,
    pub head_ref_name: String,
    pub head_oid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPullRequest {
    number: u64,
    state: String,
    head_ref_name: String,
    head_ref_oid: String,
    #[serde(default)]
    is_cross_repository: bool,
}

impl RawPullRequest {
    fn into_worktree(self) -> Option<WorktreePullRequest> {
        if self.is_cross_repository {
            return None;
        }
        let state = match self.state.as_str() {
            "OPEN" => WorktreePullRequestState::Open,
            "MERGED" => WorktreePullRequestState::Merged,
            "CLOSED" => WorktreePullRequestState::Closed,
            _ => return None,
        };
        Some(WorktreePullRequest {
            number: self.number,
            state,
            head_ref_name: self.head_ref_name,
            head_oid: self.head_ref_oid,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MergedPullRequestCheck {
    ExactHead,
    BranchMergedDifferentHead,
    Rejected(String),
}

/// Recent pull requests across the repository, newest first. Cross-repository
/// fork heads are excluded so a same-named branch can never supply a merge state.
pub(crate) fn repo_pull_request_states(
    project_path: &Path,
) -> Result<Vec<WorktreePullRequest>, GitHubError> {
    repo_pull_request_states_with(&gh_executable(), project_path)
}

pub(super) fn repo_pull_request_states_with(
    executable: &(impl Gh + ?Sized),
    project_path: &Path,
) -> Result<Vec<WorktreePullRequest>, GitHubError> {
    let project = executable.project(project_path)?;
    let mut command = github_command(executable, project.path());
    command.args([
        "pr",
        "list",
        "--state=all",
        "--limit=200",
        "--json",
        "number,state,headRefName,headRefOid,isCrossRepository",
    ]);
    let output = executable.output(command, TIMEOUT)?;
    let requests: Vec<RawPullRequest> = serde_json::from_slice(&output)?;
    Ok(requests
        .into_iter()
        .filter_map(RawPullRequest::into_worktree)
        .collect())
}

/// Recent pull requests for this repository's branch, newest first. Cross-repository
/// fork heads are excluded so a same-named branch can never supply a merge state.
#[cfg(test)]
pub(super) fn pull_request_states_with(
    executable: &(impl Gh + ?Sized),
    project_path: &Path,
    branch: &str,
) -> Result<Vec<WorktreePullRequest>, GitHubError> {
    if branch.is_empty() {
        return Ok(Vec::new());
    }
    let project = executable.project(project_path)?;
    let mut command = github_command(executable, project.path());
    command
        .args(["pr", "list", "--state=all", "--limit=100"])
        .arg(format!("--head={branch}"))
        .args([
            "--json",
            "number,state,headRefName,headRefOid,isCrossRepository",
        ]);
    let output = executable.output(command, TIMEOUT)?;
    let requests: Vec<RawPullRequest> = serde_json::from_slice(&output)?;
    Ok(requests
        .into_iter()
        .filter(|request| request.head_ref_name == branch)
        .filter_map(RawPullRequest::into_worktree)
        .collect())
}

/// Re-read a pull request and confirm it is merged from this repository's exact
/// branch. Distinguishes an exact head match from a merged branch whose head was
/// rebased or auto-updated on GitHub, while explicitly rejecting forks, closed,
/// open, or mismatched-branch PRs.
pub(crate) fn verify_merged_pull_request(
    project_path: &Path,
    number: u64,
    branch: &str,
    head_oid: &str,
) -> Result<MergedPullRequestCheck, GitHubError> {
    verify_merged_pull_request_with(&gh_executable(), project_path, number, branch, head_oid)
}

pub(super) fn verify_merged_pull_request_with(
    executable: &(impl Gh + ?Sized),
    project_path: &Path,
    number: u64,
    branch: &str,
    head_oid: &str,
) -> Result<MergedPullRequestCheck, GitHubError> {
    if number == 0 || branch.is_empty() {
        return Ok(MergedPullRequestCheck::Rejected(
            "Pull request identity is incomplete; refresh the worktree list.".into(),
        ));
    }
    validate_head(head_oid)?;
    let project = executable.project(project_path)?;
    let mut command = github_command(executable, project.path());
    command.arg("pr").arg("view").arg(number.to_string()).args([
        "--json",
        "number,state,headRefName,headRefOid,isCrossRepository",
    ]);
    let output = executable.output(command, TIMEOUT)?;
    let request: RawPullRequest = serde_json::from_slice(&output)?;
    let Some(request) = request.into_worktree() else {
        return Ok(MergedPullRequestCheck::Rejected(
            "Pull request head is from another repository; refusing to prune.".into(),
        ));
    };
    if request.number != number
        || request.state != WorktreePullRequestState::Merged
        || request.head_ref_name != branch
    {
        return Ok(MergedPullRequestCheck::Rejected(
            "Pull request is not the merged head for this worktree; refresh and try again.".into(),
        ));
    }
    if request.head_oid.eq_ignore_ascii_case(head_oid) {
        Ok(MergedPullRequestCheck::ExactHead)
    } else {
        Ok(MergedPullRequestCheck::BranchMergedDifferentHead)
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{
        env, fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(list: serde_json::Value, view: serde_json::Value) -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let path = env::temp_dir().join(format!(
                "caelum-worktree-gh-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            let path = path.canonicalize().unwrap();
            fs::write(path.join("list.json"), list.to_string()).unwrap();
            fs::write(path.join("view.json"), view.to_string()).unwrap();
            crate::test_support::write_executable(
                &path.join("gh"),
                r#"#!/bin/sh
printf '%s\n' "$@" > arguments
case "$*" in
  *"pr list"*) cat list.json ;;
  *"pr view"*) cat view.json ;;
  *) exit 1 ;;
esac
"#,
            );
            Self(path)
        }

        fn states(&self, branch: &str) -> Result<Vec<WorktreePullRequest>, GitHubError> {
            pull_request_states_with(&self.0.join("gh"), &self.0, branch)
        }

        fn verify(
            &self,
            number: u64,
            branch: &str,
            head: &str,
        ) -> Result<MergedPullRequestCheck, GitHubError> {
            verify_merged_pull_request_with(&self.0.join("gh"), &self.0, number, branch, head)
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn request(
        number: u64,
        state: &str,
        branch: &str,
        head: &str,
        fork: bool,
    ) -> serde_json::Value {
        json!({
            "number": number,
            "state": state,
            "headRefName": branch,
            "headRefOid": head,
            "isCrossRepository": fork
        })
    }

    #[test]
    fn lifecycle_lists_only_same_repository_branch_heads() {
        let head = "a".repeat(40);
        let fixture = Fixture::new(
            json!([
                request(1, "MERGED", "feature/one", &head, false),
                request(2, "MERGED", "feature/one", &head, true),
                request(3, "OPEN", "feature/two", &head, false),
                request(4, "CLOSED", "other", &head, false),
                request(5, "UNKNOWN", "feature/one", &head, false)
            ]),
            json!({}),
        );
        let states = fixture.states("feature/one").unwrap();
        assert_eq!(
            states,
            [WorktreePullRequest {
                number: 1,
                state: WorktreePullRequestState::Merged,
                head_ref_name: "feature/one".into(),
                head_oid: head,
            }]
        );
        assert_eq!(fixture.states("").unwrap(), []);
        let arguments = fs::read_to_string(fixture.0.join("arguments")).unwrap();
        assert!(arguments.contains("--state=all\n--limit=100\n--head=feature/one\n"));
        assert!(arguments.contains("isCrossRepository"));
    }

    #[test]
    fn merged_verification_rejects_stale_branch_head_state_and_forks() {
        let head = "b".repeat(40);
        for value in [
            request(9, "CLOSED", "feature/one", &head, false),
            request(9, "MERGED", "other", &head, false),
            request(8, "MERGED", "feature/one", &head, false),
            request(9, "MERGED", "feature/one", &head, true),
        ] {
            let fixture = Fixture::new(json!([]), value);
            assert!(matches!(
                fixture.verify(9, "feature/one", &head).unwrap(),
                MergedPullRequestCheck::Rejected(_)
            ));
        }
        let different_head = Fixture::new(
            json!([]),
            request(9, "MERGED", "feature/one", &"c".repeat(40), false),
        );
        assert_eq!(
            different_head.verify(9, "feature/one", &head).unwrap(),
            MergedPullRequestCheck::BranchMergedDifferentHead
        );
        let fixture = Fixture::new(json!([]), request(9, "MERGED", "feature/one", &head, false));
        assert_eq!(
            fixture.verify(9, "feature/one", &head).unwrap(),
            MergedPullRequestCheck::ExactHead
        );
    }
}
