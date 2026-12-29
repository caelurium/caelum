use crate::projects::ProjectError;
use thiserror::Error;

mod auto_merge;
pub(crate) mod cache;
mod checks;
mod command;
mod host;
mod identity;
mod image;
pub(crate) mod paste;
mod pull_request;
mod review;
mod turn;
mod vm_branch;
mod worktree;

use command::{gh_executable, github_command};
use host::Gh;
use identity::{validate_head, PullRequestUrl};

pub use auto_merge::set_pull_request_auto_merge;
pub use cache::CachedReview;
pub use checks::{parse_actions_run, pull_request_check_logs};
pub use image::ReviewImage;
pub use pull_request::{
    merge_pull_request, open_pull_request, pull_request_details, update_pull_request_branch,
};
pub(crate) use review::write::write_review;
pub use review::{pull_request_feedback, pull_request_files};
pub(crate) use turn::turn_pull_request;
pub(crate) use vm_branch::create_vm_branch;
pub(crate) use worktree::{
    repo_pull_request_states, verify_merged_pull_request, MergedPullRequestCheck,
    WorktreePullRequest, WorktreePullRequestState,
};

#[derive(Debug, Error)]
pub enum GitHubError {
    #[error("Invalid GitHub pull request URL")]
    InvalidUrl,
    #[error("Invalid pull request head commit; refresh the pull request and try again")]
    InvalidHead,
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error("GitHub CLI is unavailable: {0}")]
    Io(#[from] std::io::Error),
    #[error("GitHub request failed: {0}")]
    Command(String),
    #[error("Invalid GitHub pull request response: {0}")]
    Response(#[from] serde_json::Error),
}

#[cfg(test)]
pub(crate) use worktree::{
    repo_pull_request_states_with as repo_pull_request_states_with_executable,
    verify_merged_pull_request_with as verify_merged_pull_request_with_executable,
};

#[cfg(all(test, unix))]
mod tests;
