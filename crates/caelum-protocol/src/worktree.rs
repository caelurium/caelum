use serde::{Deserialize, Serialize};

/// Session activity used to decide whether a clean worktree is idle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeActivity {
    #[serde(default)]
    pub last_activity_ms: Option<u64>,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub queued: bool,
    #[serde(default)]
    pub runner: bool,
}

/// The safety state of one Caelum-managed worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeLifecycle {
    pub path: String,
    pub branch: Option<String>,
    pub head_oid: String,
    pub pr_number: Option<u64>,
    pub flags: Vec<WorktreeLifecycleFlag>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeLifecycleFlag {
    Merged,
    Closed,
    CleanIdle,
    Dirty,
    Unpushed,
    Running,
    Queued,
    Runner,
    /// At least one ignored path is not explicitly disposable.
    Ignored,
    /// Every ignored path is covered by the repository's local policy.
    DisposableIgnored,
    Locked,
    Unavailable,
}

impl WorktreeLifecycle {
    /// Reasons to keep a checkout even if Git otherwise considers it clean.
    pub fn inspection_blocker(&self) -> Option<&'static str> {
        if self.flags.contains(&WorktreeLifecycleFlag::Unavailable) {
            Some("Checkout unavailable or Git status and ignored paths could not be verified.")
        } else if self.flags.contains(&WorktreeLifecycleFlag::Ignored) {
            Some("Contains ignored files not marked disposable. Review them with Delete worktree.")
        } else {
            None
        }
    }

    /// Only a clean, idle-safe worktree whose pull request was merged is eligible.
    pub fn eligible(&self) -> bool {
        self.flags.contains(&WorktreeLifecycleFlag::Merged)
            && self.inspection_blocker().is_none()
            && !self.flags.iter().any(|flag| {
                matches!(
                    flag,
                    WorktreeLifecycleFlag::Dirty
                        | WorktreeLifecycleFlag::Unpushed
                        | WorktreeLifecycleFlag::Running
                        | WorktreeLifecycleFlag::Queued
                        | WorktreeLifecycleFlag::Runner
                        | WorktreeLifecycleFlag::Locked
                )
            })
    }
}

/// Lifecycle classification for every Caelum-managed worktree in a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeLifecycleSnapshot {
    pub project: String,
    pub worktrees: Vec<WorktreeLifecycle>,
}

/// The outcome of a guarded batch prune, including why each worktree was skipped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreePruneReport {
    pub project: String,
    pub removed: Vec<String>,
    pub skipped: Vec<(String, String)>,
    pub automatic: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lifecycle(flags: Vec<WorktreeLifecycleFlag>) -> WorktreeLifecycle {
        WorktreeLifecycle {
            path: "/worktree".into(),
            branch: Some("feature".into()),
            head_oid: "a".repeat(40),
            pr_number: Some(1),
            flags,
        }
    }

    #[test]
    fn only_unblocked_merged_lifecycles_are_eligible() {
        assert!(lifecycle(vec![WorktreeLifecycleFlag::Merged]).eligible());
        assert!(lifecycle(vec![
            WorktreeLifecycleFlag::Merged,
            WorktreeLifecycleFlag::CleanIdle
        ])
        .eligible());
        assert!(lifecycle(vec![
            WorktreeLifecycleFlag::Merged,
            WorktreeLifecycleFlag::DisposableIgnored
        ])
        .eligible());
        for flag in [
            WorktreeLifecycleFlag::Dirty,
            WorktreeLifecycleFlag::Ignored,
            WorktreeLifecycleFlag::Unpushed,
            WorktreeLifecycleFlag::Running,
            WorktreeLifecycleFlag::Queued,
            WorktreeLifecycleFlag::Runner,
            WorktreeLifecycleFlag::Locked,
            WorktreeLifecycleFlag::Unavailable,
        ] {
            assert!(!lifecycle(vec![WorktreeLifecycleFlag::Merged, flag]).eligible());
        }
        assert!(!lifecycle(vec![WorktreeLifecycleFlag::Closed]).eligible());
        assert!(!lifecycle(vec![WorktreeLifecycleFlag::CleanIdle]).eligible());
    }

    #[test]
    fn lifecycle_contracts_use_camel_case_json() {
        let value = serde_json::to_value(lifecycle(vec![
            WorktreeLifecycleFlag::CleanIdle,
            WorktreeLifecycleFlag::Merged,
        ]))
        .unwrap();
        assert_eq!(value["headOid"], "a".repeat(40));
        assert_eq!(value["prNumber"], 1);
        assert_eq!(value["flags"], serde_json::json!(["cleanIdle", "merged"]));
        let activity: WorktreeActivity = serde_json::from_value(
            serde_json::json!({"lastActivityMs": 12, "busy": true, "queued": true, "runner": true}),
        )
        .unwrap();
        assert_eq!(
            activity,
            WorktreeActivity {
                last_activity_ms: Some(12),
                busy: true,
                queued: true,
                runner: true,
            }
        );
    }
}
