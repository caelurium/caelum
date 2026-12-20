use std::{
    collections::BTreeSet,
    env,
    ffi::OsString,
    fs::{self, DirBuilder},
    path::{Component, Path, PathBuf},
};

#[cfg(unix)]
use std::{
    fs::Permissions,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
};

mod git;
pub(in crate::automations) mod ownership;
#[cfg(test)]
pub(super) use git::fetch_pull_request_for_test;
use git::{
    discover_filters, git, git_at, git_owned, git_text, git_text_at, require_success, stderr,
};

const MAX_RUN_ID_BYTES: usize = 48;

pub(super) struct Prepared {
    pub(super) cwd: PathBuf,
    pub(super) home: PathBuf,
    pub(super) tmp: PathBuf,
    pub(super) root: PathBuf,
    git_file: Vec<u8>,
    dirs: RunDirs,
}

pub(super) fn prepare(
    project: &Path,
    run_id: &str,
    base_oid: Option<&str>,
    repository_slug: Option<&str>,
    pull_request: Option<u64>,
    roots: Option<&[PathBuf]>,
) -> Result<Prepared, String> {
    let project = canonical_directory(project, "Project")?;
    let repository = git_text(&project, &["rev-parse", "--show-toplevel"])?;
    let repository = canonical_directory(Path::new(repository.trim()), "Repository")?;
    if !project.starts_with(&repository) {
        return Err("Project is outside its Git repository.".into());
    }
    fetch_event_base(
        &repository,
        &project,
        base_oid,
        repository_slug,
        pull_request,
    )?;
    let prefix = project
        .strip_prefix(&repository)
        .map_err(|_| "Project is outside its Git repository.".to_string())?
        .to_path_buf();
    validate_prefix(&prefix)?;

    let base_oid = resolve_base(&repository, base_oid)?;
    if !prefix.as_os_str().is_empty() {
        let tree = format!("{base_oid}:{}", slash_path(&prefix));
        let kind = git_text(&repository, &["cat-file", "-t", &tree])?;
        if kind.trim() != "tree" {
            return Err(format!(
                "Project directory '{}' is missing from the pinned commit.",
                prefix.display()
            ));
        }
    }

    let worktrees = list_worktrees(&repository)?;
    let mut dirs = allocate(run_id, &worktrees, roots)?;
    let filters = match discover_filters(&repository) {
        Ok(filters) => filters,
        Err(error) => {
            abort(&dirs, &[]);
            return Err(error);
        }
    };
    dirs.filters.clone_from(&filters);
    let args = vec![
        OsString::from("worktree"),
        OsString::from("add"),
        OsString::from("--detach"),
        OsString::from("--"),
        dirs.checkout.as_os_str().to_owned(),
        OsString::from(&base_oid),
    ];
    if let Err(error) = git_owned(&dirs, &repository, &args, &filters) {
        abort(&dirs, &filters);
        return Err(error);
    }

    let verified = (|| {
        let head = git_text_at(
            &dirs,
            &dirs.checkout,
            &["rev-parse", "--verify", "HEAD^{commit}"],
        )?;
        if head.trim() != base_oid {
            return Err("Managed checkout does not match the pinned commit.".into());
        }
        let top = git_text_at(&dirs, &dirs.checkout, &["rev-parse", "--show-toplevel"])?;
        let top = canonical_directory(Path::new(top.trim()), "Managed checkout")?;
        if top != dirs.checkout {
            return Err("Managed checkout resolved to an unexpected directory.".into());
        }
        let status = git_at(
            &dirs,
            &dirs.checkout,
            &[
                "status",
                "--porcelain=v2",
                "-z",
                "--untracked-files=all",
                "--ignored=matching",
                "--no-renames",
            ],
            &filters,
        )?;
        if !status.status.success() || !status.stdout.is_empty() {
            return Err("Managed checkout was not clean after creation.".into());
        }
        Ok(())
    })();
    if let Err(error) = verified {
        abort(&dirs, &filters);
        return Err(error);
    }
    if let Err(error) = reject_tracked_symlinks(&dirs, &dirs.checkout, &filters) {
        abort(&dirs, &filters);
        return Err(error);
    }

    let cwd = if prefix.as_os_str().is_empty() {
        dirs.checkout.clone()
    } else {
        dirs.checkout.join(&prefix)
    };
    let cwd = cwd
        .canonicalize()
        .map_err(|error| format!("Could not resolve the managed project directory: {error}"))?;
    if !cwd.starts_with(&dirs.checkout) || !cwd.is_dir() {
        abort(&dirs, &filters);
        return Err("Managed project directory escaped its checkout.".into());
    }
    let git_file = match read_git_pointer(&dirs.checkout) {
        Ok(git_file) => git_file,
        Err(error) => {
            abort(&dirs, &filters);
            return Err(error);
        }
    };

    if let Err(error) = ownership::register(&dirs.checkout) {
        abort(&dirs, &filters);
        return Err(error);
    }
    Ok(Prepared {
        cwd,
        home: dirs.home.clone(),
        tmp: dirs.tmp.clone(),
        root: dirs.checkout.clone(),
        git_file,
        dirs,
    })
}

pub(super) fn verify_git_pointer(prepared: &Prepared) -> Result<(), String> {
    if read_git_pointer(&prepared.root)? == prepared.git_file {
        Ok(())
    } else {
        Err("Automation run modified the managed checkout's Git metadata.".into())
    }
}

fn read_git_pointer(checkout: &Path) -> Result<Vec<u8>, String> {
    let path = checkout.join(".git");
    let metadata = fs::symlink_metadata(&path)
        .map_err(|error| format!("Could not inspect the managed Git metadata: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err("Managed checkout Git metadata is not a regular file.".into());
    }
    fs::read(&path).map_err(|error| format!("Could not read the managed Git metadata: {error}"))
}

pub(super) fn verify_unchanged(prepared: &Prepared) -> Result<(), String> {
    let status = git_at(
        &prepared.dirs,
        &prepared.root,
        &[
            "status",
            "--porcelain=v2",
            "-z",
            "--untracked-files=all",
            "--ignored=matching",
            "--no-renames",
        ],
        &prepared.dirs.filters,
    )?;
    if !status.status.success() {
        return Err(format!(
            "Could not verify the read-only checkout: {}",
            stderr(&status)
        ));
    }
    if status.stdout.is_empty() {
        Ok(())
    } else {
        Err("Read-only Codex run modified its managed checkout.".into())
    }
}

fn reject_tracked_symlinks(
    dirs: &RunDirs,
    checkout: &Path,
    filters: &[String],
) -> Result<(), String> {
    let output = git_at(dirs, checkout, &["ls-files", "--stage", "-z"], filters)?;
    if !output.status.success() {
        return Err(format!(
            "Could not inspect the managed checkout: {}",
            stderr(&output)
        ));
    }
    if let Some(entry) = output
        .stdout
        .split(|byte| *byte == 0)
        .find(|entry| entry.starts_with(b"120000 "))
    {
        let path = entry
            .splitn(2, |byte| *byte == b'\t')
            .nth(1)
            .map(|path| String::from_utf8_lossy(path).into_owned())
            .unwrap_or_else(|| "unknown".to_owned());
        return Err(format!(
            "The automation checkout contains symlink `{path}`; refusing to follow it."
        ));
    }
    Ok(())
}

fn fetch_event_base(
    repository: &Path,
    project: &Path,
    base_oid: Option<&str>,
    repository_slug: Option<&str>,
    pull_request: Option<u64>,
) -> Result<(), String> {
    fetch_event_base_with(
        repository,
        project,
        base_oid,
        repository_slug,
        pull_request,
        false,
        None,
    )
}

#[cfg(test)]
pub(super) fn fetch_event_base_for_test(
    repository: &Path,
    project: &Path,
    base_oid: Option<&str>,
    repository_slug: Option<&str>,
    pull_request: Option<u64>,
    origin: Option<&str>,
) -> Result<(), String> {
    fetch_event_base_with(
        repository,
        project,
        base_oid,
        repository_slug,
        pull_request,
        true,
        origin,
    )
}

#[allow(clippy::too_many_arguments)]
fn fetch_event_base_with(
    repository: &Path,
    project: &Path,
    base_oid: Option<&str>,
    repository_slug: Option<&str>,
    pull_request: Option<u64>,
    allow_file: bool,
    origin_override: Option<&str>,
) -> Result<(), String> {
    let Some(oid) = base_oid else {
        return Ok(());
    };
    if !valid_oid(oid) {
        return Err("Automation base must be a full commit ID.".into());
    }
    let oid = oid.to_ascii_lowercase();
    if has_commit(repository, &oid)? {
        return Ok(());
    }
    let Some(number) = pull_request else {
        return Err(format!(
            "The event commit {oid} is not available locally; only pull request events can fetch it."
        ));
    };
    let slug = repository_slug.ok_or_else(|| {
        "The event repository is missing, so its pull request cannot be fetched.".to_owned()
    })?;
    let project = project
        .to_str()
        .ok_or_else(|| "The project path is not valid UTF-8.".to_owned())?;
    let origin = match origin_override {
        Some(origin) => origin.to_owned(),
        None => crate::git::GitClient::new()
            .github_origin(project)
            .map_err(|_| {
                "A GitHub origin is required to fetch a pull request commit.".to_owned()
            })?,
    };
    if !origin.eq_ignore_ascii_case(slug) {
        return Err(format!(
            "The project origin {origin} does not match the event repository {slug}; refusing to fetch."
        ));
    }
    git::fetch_pull_request_with(repository, number, allow_file)?;
    if !has_commit(repository, &oid)? {
        return Err(format!(
            "The pull request head no longer points at the event commit {oid}; the run was not started."
        ));
    }
    Ok(())
}

fn has_commit(repository: &Path, oid: &str) -> Result<bool, String> {
    let expression = format!("{oid}^{{commit}}");
    let output = git(repository, &["cat-file", "-e", &expression], &[])?;
    Ok(output.status.success())
}

fn resolve_base(repository: &Path, requested: Option<&str>) -> Result<String, String> {
    let requested = match requested {
        Some(oid) => {
            if !valid_oid(oid) {
                return Err("Automation base must be a full commit ID.".into());
            }
            oid.to_ascii_lowercase()
        }
        None => "HEAD".into(),
    };
    let expression = format!("{requested}^{{commit}}");
    let resolved = git_text(repository, &["rev-parse", "--verify", &expression])?;
    let resolved = resolved.trim().to_ascii_lowercase();
    if !valid_oid(&resolved) {
        return Err("Could not verify the automation base commit.".into());
    }
    if requested != "HEAD" && resolved != requested {
        return Err("Automation base does not name a commit.".into());
    }
    Ok(resolved)
}

fn valid_oid(value: &str) -> bool {
    matches!(value.len(), 40 | 64) && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn list_worktrees(repository: &Path) -> Result<Vec<PathBuf>, String> {
    let output = git(repository, &["worktree", "list", "--porcelain", "-z"], &[])?;
    require_success(&output, "list worktrees")?;
    let mut worktrees = BTreeSet::new();
    for field in output.stdout.split(|byte| *byte == 0) {
        let Some(path) = field.strip_prefix(b"worktree ") else {
            continue;
        };
        let path = PathBuf::from(String::from_utf8_lossy(path).into_owned());
        worktrees.insert(canonical_or_absolute(&path));
    }
    worktrees.insert(repository.to_path_buf());
    Ok(worktrees.into_iter().collect())
}

fn allocate(
    run_id: &str,
    worktrees: &[PathBuf],
    roots: Option<&[PathBuf]>,
) -> Result<RunDirs, String> {
    let candidates = match roots {
        Some(roots) => roots.to_vec(),
        None => default_roots(),
    };
    let mut last_error = None;
    for candidate in candidates {
        let root = match prepare_root(&candidate, worktrees) {
            Ok(root) => root,
            Err(error) => {
                last_error = Some(error);
                continue;
            }
        };
        match RunDirs::new(&root, run_id) {
            Ok(dirs) if !inside_any(&dirs.run_dir, worktrees) => return Ok(dirs),
            Ok(dirs) => {
                let _ = fs::remove_dir_all(&dirs.run_dir);
                last_error = Some("Managed checkout would be inside a project checkout.".into());
            }
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| "No managed checkout location is available.".into()))
}

fn default_roots() -> Vec<PathBuf> {
    let mut roots = vec![env::temp_dir().join("caelum-automations")];
    if let Some(home) = env::var_os("HOME") {
        roots.push(PathBuf::from(home).join(".cache/caelum/automations"));
    }
    roots
}

fn prepare_root(candidate: &Path, worktrees: &[PathBuf]) -> Result<PathBuf, String> {
    let candidate = absolute(candidate)?;
    let mut existing = candidate.as_path();
    while !existing.exists() {
        existing = existing
            .parent()
            .ok_or_else(|| "Managed checkout root has no existing parent.".to_string())?;
    }
    let canonical_existing = existing
        .canonicalize()
        .map_err(|error| format!("Could not resolve managed checkout root: {error}"))?;
    let suffix = candidate
        .strip_prefix(existing)
        .map_err(|_| "Managed checkout root is not absolute.".to_string())?;
    let resolved = canonical_existing.join(suffix);
    if inside_any(&resolved, worktrees) {
        return Err("Managed checkout root is inside a project checkout.".into());
    }
    fs::create_dir_all(&resolved)
        .map_err(|error| format!("Could not create managed checkout root: {error}"))?;
    let resolved = resolved
        .canonicalize()
        .map_err(|error| format!("Could not resolve managed checkout root: {error}"))?;
    if inside_any(&resolved, worktrees) {
        return Err("Managed checkout root is inside a project checkout.".into());
    }
    secure_directory(&resolved)?;
    Ok(resolved)
}

fn secure_directory(path: &Path) -> Result<(), String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|error| format!("Could not inspect managed checkout root: {error}"))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err("Managed checkout root is not a private directory.".into());
    }
    #[cfg(unix)]
    {
        if metadata.uid() != rustix::process::geteuid().as_raw() {
            return Err("Managed checkout root is owned by another user.".into());
        }
        fs::set_permissions(path, Permissions::from_mode(0o700))
            .map_err(|error| format!("Could not secure managed checkout root: {error}"))?;
    }
    Ok(())
}

struct RunDirs {
    root: PathBuf,
    run_dir: PathBuf,
    checkout: PathBuf,
    hooks: PathBuf,
    home: PathBuf,
    tmp: PathBuf,
    empty_config: PathBuf,
    empty_attributes: PathBuf,
    filters: Vec<String>,
}

impl RunDirs {
    fn new(root: &Path, run_id: &str) -> Result<Self, String> {
        let name = format!("{}-{}", slug(run_id), uuid::Uuid::new_v4().simple());
        let run_dir = root.join(name);
        create_private_directory(&run_dir)?;
        let dirs = Self {
            root: root.to_path_buf(),
            checkout: run_dir.join("checkout"),
            hooks: run_dir.join("hooks"),
            home: run_dir.join("home"),
            tmp: run_dir.join("tmp"),
            empty_config: run_dir.join("empty.gitconfig"),
            empty_attributes: run_dir.join("empty.gitattributes"),
            run_dir,
            filters: Vec::new(),
        };
        let result = (|| {
            for directory in [&dirs.hooks, &dirs.home, &dirs.tmp] {
                create_private_directory(directory)?;
            }
            fs::write(&dirs.empty_config, b"")
                .map_err(|error| format!("Could not prepare Git configuration: {error}"))?;
            fs::write(&dirs.empty_attributes, b"")
                .map_err(|error| format!("Could not prepare Git attributes: {error}"))?;
            Ok(())
        })();
        if let Err(error) = result {
            let _ = fs::remove_dir_all(&dirs.run_dir);
            return Err(error);
        }
        Ok(dirs)
    }
}

fn slug(run_id: &str) -> String {
    let mut value: String = run_id
        .chars()
        .take(MAX_RUN_ID_BYTES)
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_') {
                character
            } else {
                '-'
            }
        })
        .collect();
    value = value.trim_matches('-').to_owned();
    if value.is_empty() {
        "run".into()
    } else {
        value
    }
}

fn abort(dirs: &RunDirs, filters: &[String]) {
    let args = vec![
        OsString::from("worktree"),
        OsString::from("remove"),
        OsString::from("--force"),
        OsString::from("--"),
        dirs.checkout.as_os_str().to_owned(),
    ];
    let _ = git_owned(dirs, &dirs.root, &args, filters);
    let _ = fs::remove_dir_all(&dirs.run_dir);
}

fn canonical_directory(path: &Path, label: &str) -> Result<PathBuf, String> {
    let path = path
        .canonicalize()
        .map_err(|error| format!("Could not resolve {label}: {error}"))?;
    if !path.is_dir() {
        return Err(format!("{label} is not a directory."));
    }
    Ok(path)
}

fn canonical_or_absolute(path: &Path) -> PathBuf {
    path.canonicalize()
        .unwrap_or_else(|_| absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        env::current_dir()
            .map(|directory| directory.join(path))
            .map_err(|error| format!("Could not resolve managed checkout path: {error}"))
    }
}

fn inside_any(path: &Path, worktrees: &[PathBuf]) -> bool {
    worktrees
        .iter()
        .any(|worktree| path == worktree || path.starts_with(worktree))
}

fn validate_prefix(prefix: &Path) -> Result<(), String> {
    if prefix
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err("Project path is not a normal repository subdirectory.".into());
    }
    Ok(())
}

fn slash_path(path: &Path) -> String {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(value) => Some(value.to_string_lossy()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn create_private_directory(path: &Path) -> Result<(), String> {
    let mut builder = DirBuilder::new();
    #[cfg(unix)]
    builder.mode(0o700);
    builder.create(path).map_err(|error| {
        format!(
            "Could not create managed directory '{}': {error}",
            path.display()
        )
    })
}
