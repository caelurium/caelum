//! The CLI/desktop launch contract. URLs deliver project opens to cold and running apps.
use reqwest::Url;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// Only these tools from our stdio adapter are eligible for automatic approval.
pub const MCP_TOOLS: &[&str] = &[
    "groups_list",
    "groups_save",
    "groups_delete",
    "sessions_projects",
    "sessions_list",
    "sessions_status",
    "sessions_read",
    "sessions_create",
    "sessions_send",
    "sessions_archive",
    "machines_list",
    "worktrees_list",
    "worktrees_create",
];

/// Enable session tools only after starting or discovering the desktop API.
pub fn enable_mcp(
    store: &Path,
    codex: &mut crate::codex::CodexProvider,
    opencode: &mut crate::opencode::OpenCodeProvider,
    antigravity: &mut crate::antigravity::AntigravityProvider,
) {
    let mcp = Mcp::from_paths(
        store,
        std::env::current_exe().ok(),
        crate::executable::directories(),
    );
    codex.mcp = mcp.clone();
    opencode.mcp = mcp.clone();
    antigravity.mcp = mcp;
}

/// A shared provider can outlive the desktop and have a different HOME or cwd.
/// Pass the absolute state path, never the API token, to the stdio adapter.
#[derive(Clone, Default)]
pub(crate) struct Mcp {
    state: Arc<str>,
    commands: Arc<[PathBuf]>,
}

impl Mcp {
    fn from_paths(store: &Path, desktop: Option<PathBuf>, paths: Vec<PathBuf>) -> Self {
        let Ok(store) = std::path::absolute(store) else {
            return Self::default();
        };
        let Some(state) = store.to_str() else {
            return Self::default();
        };
        let commands = desktop
            .into_iter()
            .map(|exe| exe.with_file_name("caelum"))
            .chain(paths.into_iter().map(|dir| dir.join("caelum")))
            .filter(|path| path.is_absolute())
            .collect();
        Self {
            state: state.into(),
            commands,
        }
    }

    pub(crate) fn launch(&self, project: &crate::projects::Project) -> Option<(&str, &str)> {
        if project.is_remote() || self.commands.is_empty() {
            return None;
        }
        if !Path::new(&*self.state).with_extension("api.json").is_file() {
            return None;
        }
        let command = self.commands.iter().find_map(|path| {
            path.to_str()
                .filter(|_| crate::executable::executable(path))
        })?;
        Some((command, &self.state))
    }

    #[cfg(all(test, unix))]
    pub(crate) fn fixture(root: &Path) -> Self {
        let store = root.join("test workspace.json");
        std::fs::write(
            store.with_extension("api.json"),
            r#"{"port":1234,"token":"must-not-be-forwarded"}"#,
        )
        .unwrap();
        crate::test_support::write_executable(&root.join("caelum"), "#!/bin/sh\nexit 0\n");
        Self::from_paths(&store, None, vec![root.into()])
    }
}

pub fn project_url(path: &Path) -> Result<String, String> {
    let path = path
        .to_str()
        .filter(|_| path.is_absolute())
        .ok_or("Expected an absolute UTF-8 project path")?;
    let mut url = Url::parse("caelum://open").expect("static URL");
    url.query_pairs_mut().append_pair("path", path);
    Ok(url.into())
}

pub fn project_from_url(value: &str) -> Result<PathBuf, String> {
    let url = Url::parse(value).map_err(|e| e.to_string())?;
    if url.scheme() != "caelum"
        || url.host_str() != Some("open")
        || !url.path().is_empty()
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
    {
        return Err("Expected a caelum://open project link".into());
    }
    let pairs: Vec<_> = url.query_pairs().collect();
    if pairs.len() != 1 || pairs[0].0 != "path" || pairs[0].1.contains('\0') {
        return Err("Expected one project path".into());
    }
    let path = PathBuf::from(pairs[0].1.as_ref());
    if !path.is_absolute() {
        return Err("Project links require an absolute path".into());
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn mcp_requires_a_local_api_and_prefers_the_sibling_over_path() {
        use crate::{projects::Project, test_support::write_executable};
        use std::fs;

        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let project = Project::open(&root).unwrap();
        let store = root.join("workspace.json");
        let bin = root.join("bin with spaces");
        fs::create_dir(&bin).unwrap();
        let sibling = bin.join("caelum");
        let fallback = root.join("caelum");
        let mcp = Mcp::from_paths(
            &store,
            Some(bin.join("caelum-desktop")),
            vec![".".into(), root.clone()],
        );
        write_executable(&fallback, "#!/bin/sh\n");
        assert_eq!(mcp.launch(&project), None);
        fs::write(store.with_extension("api.json"), "{}").unwrap();
        assert_eq!(Mcp::default().launch(&project), None);
        assert_eq!(mcp.launch(&Project::vm_path(&root)), None);
        fs::write(&sibling, "not executable").unwrap();
        assert_eq!(mcp.launch(&project).unwrap().0, fallback.to_str().unwrap());
        write_executable(&sibling, "#!/bin/sh\n");
        assert_eq!(mcp.launch(&project).unwrap().0, sibling.to_str().unwrap());
        fs::remove_file(&sibling).unwrap();
        fs::remove_file(&fallback).unwrap();
        fs::create_dir(&fallback).unwrap();
        assert_eq!(mcp.launch(&project), None);
    }

    #[test]
    fn launch_links_roundtrip_spaces_unicode_and_url_delimiters() {
        let path = Path::new("/projects/café #1 & 2/%?+branch");
        assert_eq!(project_from_url(&project_url(path).unwrap()).unwrap(), path);
        for invalid in [
            "https://open?path=/project",
            "caelum://open?path=relative",
            "caelum://open?path=/a&path=/b",
            "caelum://open?path=/a&run=command",
            "caelum://user@open?path=/a",
            "caelum://open?path=/a%00",
        ] {
            assert!(project_from_url(invalid).is_err(), "{invalid}");
        }
    }
}
