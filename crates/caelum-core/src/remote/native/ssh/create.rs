//! Prepare a Git checkout on a personal SSH host. The transport opens one
//! verified OpenSSH master, then either reuses the exact physical checkout or
//! builds a new one in private staging and publishes it without overwriting an
//! existing folder. Only the prepared repository history crosses SSH; local
//! Git configuration, remotes and credentials never do.

mod seed;

use super::{request::SshRequest, start_master, Access, Login};
use crate::remote::{valid_root, SshMachine};
use std::{path::Path, process::Stdio, time::Duration};

/// A one-shot checkout preparation that completes on a worker thread.
pub type SshCheckoutRequest = SshRequest<String>;

const SCRIPT: &str = include_str!("create/checkout.sh");
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);
const BUILD_TIMEOUT: Duration = Duration::from_secs(300);
const OUTPUT_LIMIT: usize = 8192;

/// Create or reopen a checkout owned by Caelum on a saved personal SSH machine.
///
/// `None` prepares an empty `workspace` repository. `Some` prepares a checkout
/// of the local project's committed `HEAD`; the local path only supplies a
/// readable leaf and a stable collision-resistant suffix. The remote checkout
/// does not inherit the source worktree's Git configuration.
pub fn create_ssh_checkout(
    machine: SshMachine,
    project: Option<String>,
    wake: impl FnOnce() + Send + 'static,
) -> Result<SshCheckoutRequest, String> {
    machine.validate()?;
    if project
        .as_deref()
        .is_some_and(|project| !Path::new(project).is_absolute())
    {
        return Err(
            "Choose an absolute local project folder to prepare on the SSH machine.".into(),
        );
    }
    SshRequest::start(
        "caelum-ssh-checkout",
        async move {
            let project = project.as_deref().map(stable_project).transpose()?;
            let leaf = project
                .as_deref()
                .map_or_else(|| "workspace".into(), project_leaf);

            let tunnel = start_master(Login::Personal(&machine), "").await?;
            let access = &tunnel.access;
            let checked =
                run_script(access, &[&leaf, "", "", "check"], None, CHECK_TIMEOUT).await?;
            let root = match parse_plan(&checked, &leaf)? {
                Plan::Reuse(root) => return Ok(root),
                Plan::Create(root) => root,
            };

            let seed = match project.as_deref() {
                Some(project) => seed::from_project(project).await?,
                None => seed::Seed {
                    branch: Some("main".into()),
                    tip: None,
                    bundle: None,
                },
            };
            let built = run_script(
                access,
                &[
                    &leaf,
                    seed.branch.as_deref().unwrap_or_default(),
                    seed.tip.as_deref().unwrap_or_default(),
                    "build",
                ],
                seed.bundle,
                BUILD_TIMEOUT,
            )
            .await?;
            parse_root(&built, &root)
        },
        wake,
    )
}

enum Plan {
    Reuse(String),
    Create(String),
}

fn parse_plan(data: &[u8], leaf: &str) -> Result<Plan, String> {
    let text = std::str::from_utf8(data).map_err(|_| "Invalid SSH checkout response.")?;
    let (action, root) = text
        .strip_suffix('\n')
        .and_then(|s| s.split_once('\n'))
        .ok_or("Invalid SSH checkout response.")?;
    let parent = format!("/.caelum/checkouts/{leaf}");
    if !valid_root(root)
        || root
            .strip_suffix(&parent)
            .is_none_or(|home| !valid_root(home))
    {
        return Err("The SSH host returned an invalid checkout path.".into());
    }
    match action {
        "reuse" => Ok(Plan::Reuse(root.to_owned())),
        "create" => Ok(Plan::Create(root.to_owned())),
        _ => Err("Invalid SSH checkout response.".into()),
    }
}

fn parse_root(data: &[u8], expected: &str) -> Result<String, String> {
    let text = std::str::from_utf8(data).map_err(|_| "Invalid SSH checkout response.")?;
    if text.strip_suffix('\n') != Some(expected) {
        return Err("The SSH host published a different checkout path.".into());
    }
    Ok(expected.to_owned())
}

async fn run_script(
    access: &Access,
    arguments: &[&str],
    input: Option<std::fs::File>,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    access
        .bounded(timeout, async {
            let mut all = Vec::with_capacity(arguments.len() + 3);
            all.extend(["-c", SCRIPT, "caelum"]);
            all.extend_from_slice(arguments);
            let mut command = access.invocation("sh", &all);
            command.stdin(match input {
                Some(file) => Stdio::from(file),
                None => Stdio::null(),
            });
            let output = super::exec::capped_output(command, OUTPUT_LIMIT)
                .await
                .map_err(|error| format!("Could not read the SSH checkout response: {error}"))?;
            if !output.status.success() {
                let detail = super::diagnostic_text(&output.stderr);
                return Err(if detail.is_empty() {
                    format!("SSH checkout command failed ({}).", output.status)
                } else {
                    format!("SSH checkout command failed ({}): {detail}", output.status)
                });
            }
            Ok(output.stdout)
        })
        .await
}

fn stable_project(project: &str) -> Result<String, String> {
    let source = crate::projects::Project::open(project)
        .map_err(|error| format!("The selected project folder is not available: {error}"))?;
    source
        .path()
        .to_str()
        .filter(|path| valid_root(path))
        .map(str::to_owned)
        .ok_or_else(|| "The local project path is not supported.".into())
}

fn project_leaf(project: &str) -> String {
    let name = Path::new(project)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("project");
    let mut slug = String::new();
    for character in name.chars().take(80) {
        if character.is_ascii_alphanumeric() {
            slug.push(character.to_ascii_lowercase());
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_end_matches('-');
    let slug = if slug.is_empty() { "project" } else { slug };
    let digest = super::super::digest(project.as_bytes());
    format!("{slug}-{}", &digest[..16])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::File, os::unix::fs::symlink, process::Command as StdCommand};

    fn run_local(
        home: &Path,
        leaf: &str,
        branch: &str,
        tip: &str,
        mode: &str,
        bundle: Option<&Path>,
    ) -> std::process::Output {
        run_local_with_env(home, leaf, branch, tip, mode, bundle, &[])
    }

    fn run_local_with_env(
        home: &Path,
        leaf: &str,
        branch: &str,
        tip: &str,
        mode: &str,
        bundle: Option<&Path>,
        environment: &[(&str, String)],
    ) -> std::process::Output {
        let mut command = StdCommand::new("sh");
        command
            .arg("-c")
            .arg(SCRIPT)
            .arg("caelum")
            .arg(leaf)
            .arg(branch)
            .arg(tip)
            .arg(mode)
            .env("HOME", home)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(match bundle {
                Some(bundle) => Stdio::from(File::open(bundle).unwrap()),
                None => Stdio::null(),
            });
        for (key, value) in environment {
            command.env(key, value);
        }
        command.output().unwrap()
    }

    fn git(directory: &Path, args: &[&str]) -> String {
        let output = StdCommand::new("git")
            .current_dir(directory)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Fixture")
            .env("GIT_AUTHOR_EMAIL", "fixture@example.com")
            .env("GIT_COMMITTER_NAME", "Fixture")
            .env("GIT_COMMITTER_EMAIL", "fixture@example.com")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout)
            .unwrap()
            .trim_end()
            .to_owned()
    }

    fn source_bundle(base: &Path) -> (String, std::path::PathBuf) {
        let source = base.join("source");
        std::fs::create_dir(&source).unwrap();
        git(&source, &["init", "--quiet", "-b", "main"]);
        std::fs::write(source.join("note.txt"), "hello\n").unwrap();
        git(&source, &["add", "note.txt"]);
        git(&source, &["commit", "--quiet", "-m", "fixture"]);
        let tip = git(&source, &["rev-parse", "HEAD"]);
        let bundle = base.join("seed.bundle");
        let output = StdCommand::new("git")
            .current_dir(&source)
            .args(["bundle", "create"])
            .arg(&bundle)
            .arg("HEAD")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        (tip, bundle)
    }

    #[test]
    fn a_project_leaf_is_readable_stable_and_collision_resistant() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let one = first.path().join("My Project");
        let two = second.path().join("My Project");
        std::fs::create_dir(&one).unwrap();
        std::fs::create_dir(&two).unwrap();
        let one = stable_project(one.to_str().unwrap()).unwrap();
        let two = stable_project(two.to_str().unwrap()).unwrap();
        let leaf = project_leaf(&one);
        assert_eq!(leaf, project_leaf(&one));
        assert_ne!(leaf, project_leaf(&two));
        assert!(leaf.starts_with("my-project-"));
        assert_eq!(leaf.len(), "my-project-".len() + 16);
    }

    #[test]
    fn only_absolute_existing_project_folders_are_prepared() {
        assert!(stable_project("relative/project").is_err());
        assert!(stable_project("/definitely/not/here").is_err());
    }

    #[test]
    fn preflight_paths_must_be_the_exact_leaf_below_an_absolute_parent() {
        let leaf = "workspace";
        let root = "/home/person/.caelum/checkouts/workspace";
        assert!(matches!(
            parse_plan(format!("create\n{root}\n").as_bytes(), leaf),
            Ok(Plan::Create(path)) if path == root
        ));
        assert!(matches!(
            parse_plan(format!("reuse\n{root}\n").as_bytes(), leaf),
            Ok(Plan::Reuse(path)) if path == root
        ));
        for response in [
            "create\n/home/person/workspace\n".into(),
            "create\nrelative/workspace\n".into(),
            format!("create\n{root}\nextra\n"),
            "unknown\n/home/person/.caelum/checkouts/workspace\n".into(),
        ] {
            assert!(parse_plan(response.as_bytes(), leaf).is_err(), "{response}");
        }
    }

    #[test]
    fn a_relative_project_is_rejected_before_an_ssh_request_starts() {
        let machine = SshMachine {
            name: "Fixture".into(),
            destination: "dev-box".into(),
            port: None,
        };
        let error =
            create_ssh_checkout(machine, Some("relative/project".into()), || {}).unwrap_err();
        assert!(error.contains("absolute local project"));
    }

    #[test]
    fn linked_dot_caelum_is_rejected_without_creating_checkouts_through_it() {
        let home = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let hidden = outside.path().join("checkouts/workspace");
        std::fs::create_dir_all(&hidden).unwrap();
        git(&hidden, &["init", "--quiet"]);
        std::fs::write(hidden.join(".git/caelum-checkout"), "workspace\n").unwrap();
        symlink(outside.path(), home.path().join(".caelum")).unwrap();
        let output = run_local(home.path(), "workspace", "", "", "check", None);
        assert!(!output.status.success(), "{output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("not a folder"),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!outside.path().join("checkouts/new").exists());
        assert!(hidden.join(".git/caelum-checkout").exists());
    }

    #[test]
    fn inherited_git_repository_overrides_cannot_redirect_staging() {
        let home = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let (tip, bundle) = source_bundle(base.path());
        let decoy = base.path().join("decoy");
        std::fs::create_dir(&decoy).unwrap();
        git(&decoy, &["init", "--quiet", "-b", "main"]);
        std::fs::write(decoy.join("tracked"), "keep\n").unwrap();
        git(&decoy, &["add", "tracked"]);
        git(&decoy, &["commit", "--quiet", "-m", "decoy"]);
        let decoy_git = decoy.join(".git");
        let bad_config = base.path().join("bad-config");
        std::fs::write(
            &bad_config,
            format!(
                "[core]\n\tworktree = {}\n[filter \"evil\"]\n\tclean = false\n",
                decoy.display()
            ),
        )
        .unwrap();
        let xdg = home.path().join("config");
        std::fs::create_dir_all(xdg.join("git")).unwrap();
        std::fs::write(xdg.join("git/attributes"), "* eol=crlf\n").unwrap();
        let environment = [
            ("XDG_CONFIG_HOME", xdg.to_string_lossy().into_owned()),
            ("GIT_DIR", decoy_git.to_string_lossy().into_owned()),
            ("GIT_WORK_TREE", decoy.to_string_lossy().into_owned()),
            (
                "GIT_INDEX_FILE",
                decoy_git.join("index").to_string_lossy().into_owned(),
            ),
            (
                "GIT_CONFIG_GLOBAL",
                bad_config.to_string_lossy().into_owned(),
            ),
            ("GIT_CONFIG_NOSYSTEM", "0".into()),
            ("GIT_CONFIG_COUNT", "1".into()),
            ("GIT_CONFIG_KEY_0", "core.worktree".into()),
            ("GIT_CONFIG_VALUE_0", decoy.to_string_lossy().into_owned()),
            ("GIT_TEMPLATE_DIR", decoy.to_string_lossy().into_owned()),
            ("CDPATH", decoy.to_string_lossy().into_owned()),
        ];
        let output = run_local_with_env(
            home.path(),
            "workspace",
            "main",
            &tip,
            "build",
            Some(&bundle),
            &environment,
        );
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let root = home
            .path()
            .canonicalize()
            .unwrap()
            .join(".caelum/checkouts/workspace");
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), tip);
        assert_eq!(git(&root, &["branch", "--show-current"]), "main");
        assert_eq!(std::fs::read(root.join("note.txt")).unwrap(), b"hello\n");
        assert_eq!(
            std::fs::read_to_string(decoy.join("tracked")).unwrap(),
            "keep\n"
        );
        assert_eq!(git(&decoy, &["status", "--porcelain"]), "");
    }

    #[test]
    fn simultaneous_creators_publish_one_exact_checkout() {
        let home = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let (tip, bundle) = source_bundle(base.path());
        let leaf = "workspace";
        let root = home.path().join(".caelum/checkouts").join(leaf);
        std::fs::create_dir_all(home.path().join(".caelum/checkouts")).unwrap();
        let lock = home.path().join(".caelum/checkouts/.workspace.lock");
        std::fs::create_dir(&lock).unwrap();
        std::fs::write(lock.join("keep"), "foreign\n").unwrap();

        let run = |home: std::path::PathBuf, bundle: std::path::PathBuf, tip: String| {
            std::thread::spawn(move || {
                let root = home
                    .canonicalize()
                    .unwrap()
                    .join(".caelum/checkouts")
                    .join(leaf);
                let output = run_local(&home, leaf, "main", &tip, "build", Some(&bundle));
                assert!(
                    output.status.success(),
                    "{}",
                    String::from_utf8_lossy(&output.stderr)
                );
                assert_eq!(
                    String::from_utf8(output.stdout).unwrap(),
                    format!("{}\n", root.display())
                );
            })
        };
        let first = run(home.path().to_owned(), bundle.clone(), tip.clone());
        let second = run(home.path().to_owned(), bundle, tip.clone());
        first.join().unwrap();
        second.join().unwrap();

        assert_eq!(git(&root, &["rev-parse", "HEAD"]), tip);
        assert_eq!(git(&root, &["symbolic-ref", "--short", "HEAD"]), "main");
        assert_eq!(
            std::fs::read_to_string(root.join(".git/caelum-checkout")).unwrap(),
            format!("{leaf}\n")
        );
        assert_eq!(git(&root, &["remote"]), "");
        let stages = std::fs::read_dir(home.path().join(".caelum/checkouts"))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".stage."))
            .count();
        assert_eq!(stages, 0, "staging folders must be cleaned up");
        assert!(
            lock.join("keep").exists(),
            "unrelated lock must be preserved"
        );
    }

    #[tokio::test]
    async fn a_competing_build_must_match_the_seed_but_later_reuse_keeps_remote_work() {
        let home = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let (parent, older) = source_bundle(base.path());
        let linked = base.path().join("linked");
        let path = linked.to_str().unwrap();
        git(
            &base.path().join("source"),
            &["worktree", "add", "-q", "-b", "topic", path],
        );
        git(&linked, &["commit", "--allow-empty", "-qm", "topic"]);
        let seed = seed::from_project(path).await.unwrap();
        let tip = seed.tip.unwrap();
        let mut bundle = tempfile::NamedTempFile::new().unwrap();
        std::io::copy(&mut seed.bundle.unwrap(), &mut bundle).unwrap();
        let build = |branch: &str, tip: &str, bundle: &Path| {
            run_local(home.path(), "project", branch, tip, "build", Some(bundle))
        };
        let first = build(&seed.branch.unwrap(), &tip, bundle.path());
        assert!(first.status.success(), "{first:?}");
        let root = home.path().join(".caelum/checkouts/project");
        assert_eq!(git(&root, &["rev-parse", "HEAD^"]), parent);
        assert_eq!(git(&root, &["branch", "--show-current"]), "topic");
        std::fs::write(root.join("note.txt"), "remote edit\n").unwrap();

        // These callers already received a create plan before the first publish.
        for output in [
            build("topic", &parent, &older),
            build("other", &tip, bundle.path()),
            build("", &tip, bundle.path()),
        ] {
            assert!(!output.status.success(), "{output:?}");
            assert!(String::from_utf8_lossy(&output.stderr).contains("different"));
        }
        let check = run_local(home.path(), "project", "", "", "check", None);
        assert!(check.status.success() && check.stdout.starts_with(b"reuse\n"));
        assert_eq!(git(&root, &["rev-parse", "HEAD"]), tip);
        assert_eq!(
            std::fs::read(root.join("note.txt")).unwrap(),
            b"remote edit\n"
        );
    }
}
