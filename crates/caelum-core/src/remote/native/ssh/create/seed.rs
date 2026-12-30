//! Capture the selected worktree's identity before attempting a clone on the host.
//!
//! The seed is a bundle containing only `HEAD` and its reachable history.
//! Working-tree files, the index, refs, stashes and other branches are never
//! copied. An unborn checkout has no bundle; the caller can still create the
//! remote repository from its branch.

use super::super::{diagnostic_text, exec::capped_output};
use std::{
    fs::File,
    io::Seek,
    path::Path,
    process::{Output, Stdio},
    time::Duration,
};
use tokio::process::Command;

const PROBE_TIMEOUT: Duration = Duration::from_secs(20);
const BUNDLE_TIMEOUT: Duration = Duration::from_secs(300);
const PROBE_OUTPUT_LIMIT: usize = 64 * 1024;

/// `branch` is absent for detached HEAD, `tip` for an unborn branch.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct Seed {
    pub(super) branch: Option<String>,
    pub(super) tip: Option<String>,
    pub(super) origin: Option<String>,
}

/// Probe before bundling: a shallow or partial clone may already have its exact
/// commit on the server. Never expand a laptop's `insteadOf` credentials.
pub(super) async fn from_project(project: &str) -> Result<Seed, String> {
    let project = crate::projects::Project::open(project)
        .map_err(|error| format!("This folder cannot be used as a Git checkout: {error}"))?;
    let root = project.path();
    verify_root(root).await?;
    snapshot(root).await
}

impl Seed {
    pub(super) async fn bundle(&self, project: &str) -> Result<Option<File>, String> {
        let root = Path::new(project);
        reject_shallow(root).await?;
        let file = match &self.tip {
            Some(tip) => Some(bundle(root, tip).await?),
            None => None,
        };
        // Never publish a bundle prepared for a different worktree or HEAD.
        if &from_project(project).await? != self {
            return Err(
                "The Git checkout changed while Caelum was preparing it. Try again.".into(),
            );
        }
        Ok(file)
    }
}

/// Require the selected path to be the physical top-level of its own worktree.
/// `git rev-parse --show-toplevel` would happily return an ancestor for a
/// subdirectory; that must not silently seed a different checkout.
async fn verify_root(root: &Path) -> Result<(), String> {
    let output = probe(root, &["rev-parse", "--show-toplevel"]).await?;
    if !output.status.success() {
        return Err(
            "The selected folder is not a Git checkout. Choose the repository’s top-level folder."
                .into(),
        );
    }
    // Project::open canonicalized the selection. Compare the physical paths,
    // preserving spaces in checkout names.
    if Path::new(line(&output, "read the Git top-level folder")?) != root {
        return Err(
            "Choose the top-level folder of this Git checkout, not a folder inside it.".into(),
        );
    }
    Ok(())
}

async fn reject_shallow(root: &Path) -> Result<(), String> {
    let output = probe(root, &["rev-parse", "--is-shallow-repository"]).await?;
    match line(&output, "read the checkout depth")? {
        "true" => Err(
            "This Git checkout is shallow. Fetch its full history before creating a remote checkout."
                .into(),
        ),
        "false" => Ok(()),
        _ => Err("Git returned an unsupported checkout depth.".into()),
    }
}

async fn snapshot(root: &Path) -> Result<Seed, String> {
    let symbolic = probe(root, &["symbolic-ref", "--quiet", "HEAD"]).await?;
    let reference = match symbolic.status.code() {
        Some(1) => None, // Detached HEAD.
        _ => Some(line(&symbolic, "read the current branch")?),
    };
    let branch = match reference {
        Some(reference) => Some(
            reference
                .strip_prefix("refs/heads/")
                .filter(|name| !name.is_empty())
                .ok_or("This Git checkout’s HEAD is not a local branch.")?
                .to_owned(),
        ),
        None => None,
    };
    let head = probe(root, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]).await?;
    let tip = if head.status.code() == Some(1) {
        // Only an absent branch ref is unborn. An existing ref may instead
        // point to a missing commit, which must never seed an empty checkout.
        let reference = reference.ok_or("The selected Git HEAD has no commit.")?;
        let lookup = probe(root, &["show-ref", "--verify", "--quiet", reference]).await?;
        if lookup.status.code() != Some(1) {
            return Err("This Git checkout has an invalid HEAD. Fetch or repair it before creating a remote checkout.".into());
        }
        None
    } else {
        let oid = line(&head, "read the current commit")?;
        if !crate::remote::checkout::valid_tip(oid) {
            return Err("Git returned an invalid commit ID for the selected checkout.".into());
        }
        Some(oid.to_owned())
    };
    let config = probe(root, &["config", "--local", "--get", "remote.origin.url"]).await?;
    let origin = line(&config, "read the project origin")
        .ok()
        .filter(|url| super::repository::valid(url))
        .map(str::to_owned);
    Ok(Seed {
        branch,
        tip,
        origin,
    })
}

async fn bundle(root: &Path, tip: &str) -> Result<File, String> {
    let file_error = |e| format!("Could not prepare the private checkout bundle: {e}");
    let mut file = tempfile::tempfile().map_err(file_error)?;
    let mut create = git_command(root, &["bundle", "create", "-", "HEAD"]);
    create.stdout(Stdio::from(file.try_clone().map_err(file_error)?));
    let created = run(create, BUNDLE_TIMEOUT).await?;
    checked(&created, "prepare the checkout bundle")?;

    file.rewind().map_err(file_error)?;
    let mut inspect = git_command(root, &["bundle", "list-heads", "-"]);
    inspect.stdin(Stdio::from(file.try_clone().map_err(file_error)?));
    let heads = run(inspect, PROBE_TIMEOUT).await?;
    if line(&heads, "verify the checkout bundle")? != format!("{tip} HEAD") {
        return Err("The checkout bundle does not match the selected commit.".into());
    }
    file.rewind().map_err(file_error)?;
    Ok(file)
}

fn checked(output: &Output, operation: &str) -> Result<(), String> {
    if output.status.success() {
        Ok(())
    } else {
        let detail = diagnostic_text(&output.stderr);
        Err(
            format!("Git could not {operation} ({}). {detail}", output.status)
                .trim_end()
                .to_owned(),
        )
    }
}

fn line<'a>(output: &'a Output, operation: &str) -> Result<&'a str, String> {
    checked(output, operation)?;
    let text = std::str::from_utf8(&output.stdout).map_err(|_| "Git returned non-UTF-8 output.")?;
    let line = text.strip_suffix('\n').unwrap_or(text);
    if line.chars().any(char::is_control) {
        return Err("Git returned an unsupported line for the selected checkout.".into());
    }
    Ok(line)
}

fn git_command(project: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(project)
        .args(arguments)
        // The desktop can inherit Git's own repository environment. Never let
        // it redirect this seed at another worktree or index.
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_NAMESPACE")
        .env_remove("GIT_PREFIX")
        .env_remove("GIT_CEILING_DIRECTORIES")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_ALLOW_PROTOCOL", "")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped());
    command
}

async fn probe(project: &Path, args: &[&str]) -> Result<Output, String> {
    run(git_command(project, args), PROBE_TIMEOUT).await
}

async fn run(command: Command, timeout: Duration) -> Result<Output, String> {
    tokio::time::timeout(timeout, capped_output(command, PROBE_OUTPUT_LIMIT))
        .await
        .map_err(|_| "Git timed out while preparing the checkout. Try again.")?
        .map_err(|error| format!("Could not run Git in the selected checkout: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::isolated_git_text as git;
    use std::{fs, process::Command as StdCommand};

    fn init(directory: &Path) {
        fs::create_dir_all(directory).unwrap();
        git(directory, &["init", "--quiet", "-b", "main"]);
    }

    fn commit(directory: &Path, message: &str) -> String {
        git(directory, &["add", "-A"]);
        git(directory, &["commit", "--quiet", "-m", message]);
        git(directory, &["rev-parse", "HEAD"])
    }

    fn copy_bundle(mut bundle: File) -> tempfile::NamedTempFile {
        let mut copy = tempfile::NamedTempFile::new().unwrap();
        std::io::copy(&mut bundle, &mut copy).unwrap();
        copy
    }

    fn list_heads(bundle: &Path) -> String {
        let output = StdCommand::new("git")
            .args(["bundle", "list-heads"])
            .arg(bundle)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    #[tokio::test]
    async fn bundles_only_head_and_its_reachable_history() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo's \"checkout\"");
        init(&repo);
        fs::write(repo.join("tracked.txt"), "base\n").unwrap();
        let base = commit(&repo, "base");
        git(&repo, &["switch", "--quiet", "-c", "included"]);
        fs::write(repo.join("included.txt"), "included\n").unwrap();
        let included = commit(&repo, "included");
        git(&repo, &["switch", "--quiet", "main"]);
        git(&repo, &["merge", "--no-ff", "-qm", "merge", "included"]);
        let tip = git(&repo, &["rev-parse", "HEAD"]);
        // A tag with the branch's name makes `symbolic-ref --short` return
        // `heads/main`; the seed must still report the actual branch.
        git(&repo, &["tag", "-m", "collision tag", "main"]);

        git(&repo, &["switch", "--quiet", "-c", "other"]);
        fs::write(repo.join("other.txt"), "other\n").unwrap();
        let other = commit(&repo, "other");
        git(&repo, &["tag", "-m", "other tag", "other-tag"]);
        git(&repo, &["switch", "--quiet", "main"]);
        fs::write(repo.join("tracked.txt"), "staged\n").unwrap();
        git(&repo, &["add", "tracked.txt"]);
        fs::write(repo.join("tracked.txt"), "unstaged\n").unwrap();
        fs::write(repo.join("secret.txt"), "untracked\n").unwrap();

        let seed = from_project(repo.to_str().unwrap()).await.unwrap();
        assert_eq!(seed.branch.as_deref(), Some("main"));
        assert_eq!(seed.tip.as_deref(), Some(tip.as_str()));
        let mut file = seed.bundle(repo.to_str().unwrap()).await.unwrap().unwrap();
        assert_eq!(file.stream_position().unwrap(), 0);
        let bundle = copy_bundle(file);
        let heads = list_heads(bundle.path());
        assert_eq!(heads.lines().count(), 1, "{heads:?}");
        assert!(heads.contains(tip.as_str()));
        assert!(heads.contains(" HEAD"));

        let clone = temp.path().join("clone");
        let output = StdCommand::new("git")
            .args(["clone", "--quiet"])
            .arg(bundle.path())
            .arg(&clone)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert_eq!(git(&clone, &["rev-parse", "HEAD"]), tip);
        assert_eq!(git(&clone, &["rev-parse", "HEAD^1"]), base);
        assert_eq!(git(&clone, &["rev-parse", "HEAD^2"]), included);
        assert_eq!(git(&clone, &["show", "HEAD^2:included.txt"]), "included");
        assert_eq!(
            fs::read_to_string(clone.join("tracked.txt")).unwrap(),
            "base\n"
        );
        assert!(!clone.join("secret.txt").exists());
        assert!(
            !StdCommand::new("git")
                .args(["-C"])
                .arg(&clone)
                .args(["cat-file", "-e"])
                .arg(&other)
                .output()
                .unwrap()
                .status
                .success(),
            "an unselected branch must not be in the bundle"
        );
        assert!(
            StdCommand::new("git")
                .args(["-C"])
                .arg(&clone)
                .args(["tag", "--list", "other-tag"])
                .output()
                .unwrap()
                .stdout
                .is_empty(),
            "unselected tags must not be in the bundle"
        );
    }

    #[tokio::test]
    async fn unborn_and_detached_checkouts_have_the_expected_identity() {
        let temp = tempfile::tempdir().unwrap();
        let unborn = temp.path().join("unborn");
        init(&unborn);
        let seed = from_project(unborn.to_str().unwrap()).await.unwrap();
        assert!(seed
            .bundle(unborn.to_str().unwrap())
            .await
            .unwrap()
            .is_none());
        assert_eq!(seed.branch.as_deref(), Some("main"));
        assert!(seed.tip.is_none());

        let detached = temp.path().join("detached");
        init(&detached);
        fs::write(detached.join("file"), "one\n").unwrap();
        let tip = commit(&detached, "one");
        git(&detached, &["switch", "--quiet", "--detach", "HEAD"]);
        let seed = from_project(detached.to_str().unwrap()).await.unwrap();
        assert_eq!(seed.branch, None);
        assert_eq!(seed.tip.as_deref(), Some(tip.as_str()));
        assert!(seed
            .bundle(detached.to_str().unwrap())
            .await
            .unwrap()
            .is_some());
    }

    #[tokio::test]
    async fn rejects_non_git_subdirectories_and_broken_head_refs() {
        let temp = tempfile::tempdir().unwrap();
        let not_git = temp.path().join("not-git");
        fs::create_dir_all(&not_git).unwrap();
        let error = from_project(not_git.to_str().unwrap()).await.unwrap_err();
        assert!(error.contains("not a Git checkout"), "{error}");

        let repo = temp.path().join("repo");
        init(&repo);
        fs::write(repo.join("file"), "one\n").unwrap();
        commit(&repo, "one");
        let child = repo.join("child");
        fs::create_dir_all(&child).unwrap();
        let error = from_project(child.to_str().unwrap()).await.unwrap_err();
        assert!(error.contains("top-level folder"), "{error}");

        let broken = temp.path().join("broken");
        init(&broken);
        fs::write(broken.join("file"), "one\n").unwrap();
        commit(&broken, "one");
        fs::write(
            broken.join(".git/refs/heads/main"),
            "1111111111111111111111111111111111111111\n",
        )
        .unwrap();
        let error = from_project(broken.to_str().unwrap()).await.unwrap_err();
        assert!(error.contains("HEAD"), "{error}");
    }

    #[tokio::test]
    async fn missing_partial_clone_objects_are_not_downloaded_to_seed_a_checkout() {
        let temp = tempfile::tempdir().unwrap();
        let origin = temp.path().join("origin");
        init(&origin);
        fs::write(origin.join("missing"), "committed\n").unwrap();
        commit(&origin, "base");
        git(&origin, &["config", "uploadpack.allowFilter", "true"]);
        let partial = temp.path().join("partial");
        git(
            temp.path(),
            &[
                "clone",
                "--no-checkout",
                "--filter=blob:none",
                &format!("file://{}", origin.display()),
                "partial",
            ],
        );
        let objects = || {
            git(
                &partial,
                &["rev-list", "--objects", "--missing=print", "HEAD"],
            )
        };
        let before = objects();
        assert!(before.lines().any(|line| line.starts_with('?')));
        let project = partial.to_str().unwrap();
        let seed = from_project(project).await.unwrap();
        assert!(seed.bundle(project).await.is_err());
        assert_eq!(objects(), before);
    }

    #[tokio::test]
    async fn a_local_git_rewrite_cannot_put_laptop_credentials_in_a_clone_request() {
        let repo = tempfile::tempdir().unwrap();
        let project = repo.path().to_str().unwrap();
        init(repo.path());
        let origin = "https://example.org/team/project.git";
        git(repo.path(), &["remote", "add", "origin", origin]);
        git(
            repo.path(),
            &[
                "config",
                "url.https://secret@example.org/.insteadOf",
                "https://example.org/",
            ],
        );
        assert!(git(repo.path(), &["remote", "get-url", "origin"]).contains("secret"));
        assert_eq!(
            from_project(project).await.unwrap().origin.as_deref(),
            Some(origin)
        );
        git(
            repo.path(),
            &[
                "remote",
                "set-url",
                "origin",
                "https://secret@example.org/team/project.git",
            ],
        );
        assert_eq!(from_project(project).await.unwrap().origin, None);
    }

    #[tokio::test]
    async fn shallow_checkouts_can_be_cloned_but_not_bundled() {
        let temp = tempfile::tempdir().unwrap();
        let origin = temp.path().join("origin");
        init(&origin);
        fs::write(origin.join("one"), "one\n").unwrap();
        commit(&origin, "one");
        fs::write(origin.join("two"), "two\n").unwrap();
        commit(&origin, "two");

        let shallow = temp.path().join("shallow");
        let output = StdCommand::new("git")
            .args(["clone", "--quiet", "--depth=1"])
            .arg(format!("file://{}", origin.display()))
            .arg(&shallow)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let project = shallow.to_str().unwrap();
        git(
            &shallow,
            &["remote", "set-url", "origin", "git@github.com:org/repo.git"],
        );
        let seed = from_project(project).await.unwrap();
        assert_eq!(seed.origin.as_deref(), Some("git@github.com:org/repo.git"));
        let error = seed.bundle(project).await.unwrap_err();
        assert!(error.contains("shallow"), "{error}");
    }
}
