use super::{Attachment, Options, Provider, QueuedPrompt, Scope};
use caelum_protocol::ProjectInfo;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    ops::{Deref, DerefMut},
    path::{Path, PathBuf},
    sync::Arc,
};

mod appearance;
mod migration;
mod native_profiles;
mod recovery;
mod remote_history;

pub use appearance::TranscriptDensity;
pub use recovery::{RecoveryCopy, RecoveryPreview};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MonitorKind {
    #[default]
    Session,
    Workspace,
    Delivery,
    Performance,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MonitorPreferences {
    pub selected: MonitorKind,
    pub visible: bool,
    pub hidden_sections: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ModeThemes {
    pub light_theme_family: Option<String>,
    pub dark_theme_family: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Preferences {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub project_groups: BTreeMap<String, super::ProjectGroup>,
    pub monitor: MonitorPreferences,
    pub files: BTreeMap<String, FileWorkspace>,
    pub theme: String,
    pub theme_family: String,
    #[serde(flatten)]
    pub mode_themes: Box<ModeThemes>,
    pub accent_color: String,
    pub density: TranscriptDensity,
    pub contrast: i8,
    pub translucent_sidebar: bool,
    pub ui_font: String,
    pub code_font: String,
    pub home_background: String,
    pub group_tool_calls: bool,
    pub peaceful_mode: bool,
    pub dim_inactive_split: bool,
    pub session_scope: super::SessionScope,
    /// Sidebar group paths in manual order. An empty list follows activity;
    /// an empty path is General, which has no checkout in `projects`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub project_order: Vec<String>,
    /// Project roots in titlebar pin order, independent of open conversations.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub pinned_projects: Vec<String>,
    pub default_provider: Provider,
    pub worktree_directory: String,
    pub projects_directory: String,
    pub worktree_expanded: BTreeMap<String, bool>,
    pub trusted_worktree_setup: BTreeMap<String, String>,
    pub worktree_idle_days: u32,
    pub weekly_worktree_cleanup: bool,
    pub worktree_cleanup_last_run_ms: Option<u64>,
    pub providers: BTreeMap<String, Options>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub focus_models: BTreeMap<String, String>,
    pub favorite_models: BTreeMap<String, Vec<String>>,
    pub notifications: bool,
    pub notification_mode: String,
    pub sound_volume: u8,
    pub background_shells: bool,
    pub input_needed: bool,
    pub context_warning_percent: u8,
    pub context_critical_percent: u8,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            monitor: MonitorPreferences::default(),
            project_groups: BTreeMap::new(),
            files: BTreeMap::new(),
            theme: "system".into(),
            theme_family: Self::DEFAULT_THEME_FAMILY.into(),
            mode_themes: Box::default(),
            accent_color: "theme".into(),
            density: TranscriptDensity::Comfortable,
            contrast: 0,
            translucent_sidebar: false,
            ui_font: String::new(),
            code_font: String::new(),
            home_background: "default".into(),
            group_tool_calls: true,
            peaceful_mode: false,
            dim_inactive_split: true,
            session_scope: super::SessionScope::default(),
            project_order: Vec::new(),
            pinned_projects: Vec::new(),
            default_provider: Provider::Codex,
            worktree_directory: String::new(),
            projects_directory: String::new(),
            worktree_expanded: BTreeMap::new(),
            trusted_worktree_setup: BTreeMap::new(),
            worktree_idle_days: super::workspace::worktree_lifecycle::DEFAULT_WORKTREE_IDLE_DAYS,
            weekly_worktree_cleanup: false,
            worktree_cleanup_last_run_ms: None,
            providers: BTreeMap::new(),
            focus_models: BTreeMap::new(),
            favorite_models: BTreeMap::new(),
            notifications: true,
            notification_mode: "background".into(),
            sound_volume: 50,
            background_shells: true,
            input_needed: true,
            context_warning_percent: 75,
            context_critical_percent: 90,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FileWorkspace {
    pub scroll: BTreeMap<String, [f32; 2]>,
    pub tabs: Vec<String>,
    pub selected: Option<String>,
    pub expanded: std::collections::BTreeSet<String>,
    pub line: BTreeMap<String, usize>,
}

impl Preferences {
    pub const DEFAULT_THEME_FAMILY: &str = "caelum";

    pub fn context_thresholds(&self) -> super::ContextThresholds {
        super::ContextThresholds {
            warning_percent: self.context_warning_percent,
            critical_percent: self.context_critical_percent,
        }
        .normalized()
    }

    pub fn should_notify(&self, visible: bool) -> bool {
        self.notifications
            && self.notification_mode != "off"
            && (self.notification_mode == "always" || !visible)
    }
    /// Import the explicitly exported v1 localStorage value, never a browser DB.
    pub fn import_tauri(text: &str) -> Result<Self, String> {
        let mut value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if let Some(export) = value.get("caelum.settings.v1") {
            value = if let Some(text) = export.as_str() {
                serde_json::from_str(text).map_err(|e| e.to_string())?
            } else {
                export.clone()
            };
        }
        if !value.is_object() {
            return Err("Expected caelum.settings.v1 JSON".into());
        }
        if value.get("version").is_some_and(|v| v != 1) {
            return Err("Unsupported settings version".into());
        }
        let mut settings = Self::default();
        if let Some(theme @ ("light" | "dark" | "system")) = value["theme"].as_str() {
            settings.theme = theme.into();
        }
        if let Some(family) = value["themeFamily"]
            .as_str()
            .filter(|family| appearance::FAMILIES.contains(family))
        {
            settings.theme_family = family.into();
        }
        if let Some(accent) = value["accentColor"]
            .as_str()
            .filter(|accent| appearance::ACCENTS.contains(accent))
        {
            settings.accent_color = accent.into();
        }
        if let Some(density) = value["density"].as_str().and_then(TranscriptDensity::parse) {
            settings.density = density;
        }
        if let Some(contrast) = value["contrast"].as_i64() {
            settings.contrast = contrast.clamp(-2, 2) as i8;
        }
        if let Some(font) = value["uiFont"]
            .as_str()
            .filter(|font| !font.trim().is_empty())
        {
            settings.ui_font = font.trim().into();
        }
        if let Some(font) = value["codeFont"]
            .as_str()
            .filter(|font| !font.trim().is_empty())
        {
            settings.code_font = font.trim().into();
        }
        if value["defaultProvider"] == "opencode" {
            settings.default_provider = Provider::OpenCode;
        }
        settings.worktree_directory = value["worktreeDirectory"]
            .as_str()
            .unwrap_or_default()
            .into();
        if let Some(days) = value["worktreeIdleDays"].as_u64() {
            use super::workspace::worktree_lifecycle::{
                MAX_WORKTREE_IDLE_DAYS, MIN_WORKTREE_IDLE_DAYS,
            };
            settings.worktree_idle_days =
                days.clamp(MIN_WORKTREE_IDLE_DAYS.into(), MAX_WORKTREE_IDLE_DAYS.into()) as u32;
        }
        settings.weekly_worktree_cleanup =
            value["weeklyWorktreeCleanup"].as_bool().unwrap_or(false);
        settings.notifications = value["notifications"]["mode"] != "off";
        if let Some(mode @ ("off" | "background" | "always")) =
            value["notifications"]["mode"].as_str()
        {
            settings.notification_mode = mode.into();
        }
        settings.sound_volume = value["notifications"]["volume"]
            .as_u64()
            .unwrap_or(50)
            .min(100) as u8;
        settings.background_shells = value["notifications"]["backgroundShells"]
            .as_bool()
            .unwrap_or(true);
        settings.input_needed = value["notifications"]["inputNeeded"]
            .as_bool()
            .unwrap_or(true);
        for provider in Provider::ALL {
            let key = provider.as_str();
            let options = &value["providers"][key];
            let option = |name: &str| {
                options[name]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            };
            settings.providers.insert(
                key.into(),
                Options {
                    model: option("model"),
                    effort: option("effort"),
                    agent: option("agent"),
                    ..Default::default()
                },
            );
            let mut models: Vec<String> = value["favoriteModels"][key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
            models.sort();
            models.dedup();
            settings.favorite_models.insert(key.into(), models);
        }
        Ok(settings)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionBrief {
    pub entry: String,
    pub progress: String,
    pub next: Option<String>,
}

/// A live session and its in-flight and saved snapshots usually have identical
/// attachments and checkpoints. Share both the payload and the equality fast
/// path until an edit, while keeping the original array format on disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SnapshotList<T>(Arc<Vec<T>>);

impl<T> SnapshotList<T> {
    pub fn clear(&mut self) {
        // Sending a draft drops its attachments; don't copy them first.
        if let Some(items) = Arc::get_mut(&mut self.0) {
            items.clear();
        } else if !self.is_empty() {
            *self = Self::default();
        }
    }
}

impl<T> Default for SnapshotList<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T> From<Vec<T>> for SnapshotList<T> {
    fn from(items: Vec<T>) -> Self {
        Self(Arc::new(items))
    }
}

impl<T> Deref for SnapshotList<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<T: Clone> DerefMut for SnapshotList<T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSession {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub projects: Option<Vec<super::Binding>>,
    #[serde(default)]
    pub local_id: uuid::Uuid,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub external: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) previous_threads: std::sync::Arc<Vec<PreviousThread>>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) needs_context: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_handoff: Option<crate::remote::Continuation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vm_link: Option<crate::remote::VmLink>,
    #[serde(default)]
    pub last_activity: Option<u64>,
    pub scope: Scope,
    pub remote_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub title_refresh_turns: u8,
    #[serde(default)]
    pub manual_title: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub brief: Option<SessionBrief>,
    pub options: Options,
    pub draft: String,
    pub attachments: SnapshotList<Attachment>,
    pub failed_prompt: Option<String>,
    #[serde(default)]
    pub pending_submission: Option<QueuedPrompt>,
    pub queue: Vec<QueuedPrompt>,
    #[serde(default, skip_serializing_if = "super::AutoResume::is_idle")]
    pub auto_resume: super::AutoResume,
    #[serde(default)]
    pub inbox: Vec<super::SavedInboxPrompt>,
    pub archived: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) local_visibility: bool,
    pub reading: f32,
    #[serde(default)]
    pub unread: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<caelum_protocol::SessionOrigin>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unbound: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub draft_only: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bookmarked_entries: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: SnapshotList<crate::checkpoints::TurnCheckpoint>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub(crate) struct PreviousThread {
    pub key: super::SessionKey,
    pub context: crate::remote::Chat,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub version: u32,
    /// Consumed on first successful load, including after a crash during restore.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub recovered: bool,
    #[serde(default)]
    pub remote: crate::remote::Saved,
    #[serde(default)]
    pub home: super::HomeDraft,
    pub projects: Vec<ProjectInfo>,
    pub sessions: Vec<SavedSession>,
    pub selected: Option<usize>,
    #[serde(default)]
    pub open_tabs: Vec<super::FeedSession>,
    pub preferences: Preferences,
    #[serde(default)]
    pub remembered: BTreeMap<String, usize>,
    #[serde(default)]
    pub remembered_checkouts: BTreeMap<String, usize>,
    #[serde(default)]
    pub managed_worktrees: BTreeSet<String>,
    #[serde(default)]
    pub project_roots: BTreeMap<String, String>,
}

/// One serial writer is driven by Workspace; replacement is atomic, private, and
/// fsynced. A damaged/future file is never silently overwritten with defaults.
#[derive(Debug, Clone)]
pub struct Store(pub PathBuf);

/// Explicitly unlock before closing: a concurrently forked child can briefly
/// retain the same file description until exec closes its inherited descriptor.
pub struct StoreLock(fs::File);

impl Drop for StoreLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

impl Store {
    pub fn default_path() -> PathBuf {
        std::env::var_os("CAELUM_STATE")
            .or_else(|| std::env::var_os("CAELUM_RUNE_STATE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
                    .join(".caelum/workspace-v1.json")
            })
    }
    /// Held by the desktop for its lifetime, including while its window is hidden.
    pub fn lock(&self) -> Result<StoreLock, String> {
        let parent = self
            .0
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let file = options
            .open(self.0.with_extension("lock"))
            .map_err(|e| e.to_string())?;
        file.try_lock()
            .map_err(|e| format!("This workspace is already open, or cannot be locked: {e}"))?;
        Ok(StoreLock(file))
    }
    pub fn load(&self) -> Result<Option<Snapshot>, String> {
        self.read_snapshot().map(|s| s.map(|(state, _)| state))
    }
    fn read_snapshot(&self) -> Result<Option<(Snapshot, Vec<u8>)>, String> {
        let bytes = match fs::read(&self.0) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        Self::decode(&bytes).map(|state| Some((state, bytes)))
    }
    fn decode(bytes: &[u8]) -> Result<Snapshot, String> {
        let mut value: serde_json::Value = serde_json::from_slice(bytes)
            .map_err(|e| format!("Cannot read saved workspace: {e}"))?;
        if value["version"] != 1 {
            return Err("Unsupported workspace version; saved data was preserved".into());
        }
        if value["preferences"]["blackBackgrounds"] == true {
            value["preferences"]["themeFamily"] = "vercel".into();
            value["preferences"]["accentColor"] = "theme".into();
        }
        remote_history::retire_vm_sessions(&mut value);
        serde_json::from_value(value).map_err(|e| format!("Cannot read saved workspace: {e}"))
    }
    pub fn save(&self, state: &Snapshot) -> Result<(), String> {
        self.write(state)
            .map_err(|e| format!("Could not save drafts: {e}"))
    }
}
