use super::fixture;
use crate::remote::{
    native::{create_ssh_checkout, SshCheckoutRequest},
    SshMachine,
};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command, sync::mpsc, time::Duration};

fn start(destination: &str, project: Option<&Path>) -> (SshCheckoutRequest, mpsc::Receiver<()>) {
    let (wake, woken) = mpsc::channel();
    let request = create_ssh_checkout(
        SshMachine {
            name: "Fixture SSH".into(),
            destination: destination.into(),
            port: None,
        },
        project.map(|path| path.to_str().unwrap().to_owned()),
        move || {
            let _ = wake.send(());
        },
    )
    .unwrap();
    (request, woken)
}

fn finish((request, woken): (SshCheckoutRequest, mpsc::Receiver<()>)) -> Result<String, String> {
    woken.recv_timeout(Duration::from_secs(45)).unwrap();
    request
        .try_recv()
        .expect("the SSH result preceded the wake")
}

pub(super) fn checkout(destination: &str, project: Option<&Path>) -> Result<String, String> {
    finish(start(destination, project))
}

fn git(path: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

fn commit(path: &Path) {
    git(
        path,
        &[
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.org",
            "commit",
            "--allow-empty",
            "-qm",
            "seed",
        ],
    );
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_branch_and_worktree_actions_use_only_the_verified_host() {
    use crate::application::{Command, Reply, Task, TaskReply};

    let source = tempfile::tempdir().unwrap();
    git(source.path(), &["init", "-q", "-b", "main"]);
    commit(source.path());
    let root = checkout("caelum-fixture", Some(source.path())).unwrap();
    let path = Path::new(&root);
    git(path, &["branch", "topic/café"]);
    fs::write(path.join("remote only"), "keep").unwrap();
    let mut desktop = super::attach("caelum-fixture", &root, None);
    desktop.connected();
    let project = desktop.binding.project.clone();
    let list = || {
        Command::Task(Task::Worktrees {
            project: project.clone(),
            directory: "/laptop-only".into(),
        })
    };
    let switch = |branch: &str| {
        Command::Task(Task::SwitchBranch {
            project: project.clone(),
            branch: branch.to_owned(),
        })
    };
    let create = || {
        Command::Task(Task::CreateWorktree {
            project: project.clone(),
            directory: "/laptop-only".into(),
            base: "main".into(),
            branch: "work/owner's-change".into(),
        })
    };
    let Reply::Task(TaskReply::SshBranches {
        listing,
        checked_out,
    }) = desktop.request(list())
    else {
        panic!("expected remote branches");
    };
    assert_eq!(listing.project.path, project);
    assert_eq!(listing.branches, ["main", "topic/café"]);
    assert_eq!(checked_out["main"], root);
    assert!(listing.worktrees.is_empty());
    assert!(desktop.try_request(switch("--discard-changes")).is_err());
    let Reply::Task(TaskReply::Git(status, _)) = desktop.request(switch("topic/café")) else {
        panic!("expected updated Git status");
    };
    assert_eq!(status.project_path, project);
    assert_eq!(status.branch.as_deref(), Some("topic/café"));
    let Reply::Task(TaskReply::SshWorktree(created)) = desktop.request(create()) else {
        panic!("expected an SSH worktree");
    };
    assert_eq!(
        Path::new(&created),
        crate::worktrees::destination_preview(&listing, "work/owner's-change")
    );
    assert!(Path::new(&created)
        .starts_with(fixture().canonicalize().unwrap().join(".caelum/worktrees")));
    assert_eq!(
        git(Path::new(&created), &["branch", "--show-current"]),
        "work/owner's-change"
    );
    assert!(desktop.try_request(create()).is_err());
    assert!(desktop.try_request(switch("work/owner's-change")).is_err());
    let Reply::Task(TaskReply::SshBranches { checked_out, .. }) = desktop.request(list()) else {
        panic!("expected updated worktrees");
    };
    assert_eq!(checked_out["work/owner's-change"], created);
    assert_eq!(
        fs::read_to_string(path.join("remote only")).unwrap(),
        "keep"
    );
    assert_eq!(git(source.path(), &["branch", "--show-current"]), "main");
    assert_eq!(git(source.path(), &["branch", "--list"]), "* main");
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_creates_and_reuses_default_checkouts_over_openssh() {
    let home = fixture().canonicalize().unwrap();
    let parent = home.join(".caelum/checkouts");
    let default = parent.join("workspace");
    let known = home.join(".ssh/known_hosts");
    let pinned = fs::read(&known).unwrap();
    for destination in ["caelum-untrusted", "caelum-changed"] {
        let error = checkout(destination, None).unwrap_err();
        assert!(error.contains(destination), "{error}");
        assert!(!default.exists());
    }
    assert_eq!(fs::read(&known).unwrap(), pinned);

    // A pre-existing directory (including an unrelated Git root) is never adopted.
    let foreign = home.join("User's own folder");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("important"), "keep").unwrap();
    fs::create_dir_all(&parent).unwrap();
    symlink(&foreign, &default).unwrap();
    let create = || checkout("caelum-fixture", None);
    assert!(create().is_err());
    assert!(!foreign.join(".git").exists());
    fs::remove_file(&default).unwrap();
    fs::rename(&foreign, &default).unwrap();
    assert!(create().is_err());
    assert!(!default.join(".git").exists());
    git(&default, &["init", "-q"]);
    assert!(create().is_err());
    fs::rename(&default, &foreign).unwrap();
    assert_eq!(
        fs::read_to_string(foreign.join("important")).unwrap(),
        "keep"
    );

    let unrelated = parent.join(".workspace.lock");
    fs::create_dir(&unrelated).unwrap();
    fs::write(unrelated.join("notes"), "keep").unwrap();
    let root = create().unwrap();
    assert_eq!(fs::read_to_string(unrelated.join("notes")).unwrap(), "keep");
    assert_eq!(Path::new(&root), default);
    assert_eq!(git(&default, &["rev-parse", "--show-toplevel"]), root);
    fs::write(default.join("remote work"), "unsaved changes").unwrap();
    // The isolated SSH config maps the bare IPv6 host to this same fixture.
    assert_eq!(checkout("user@[::1]", None).unwrap(), root);
    assert_eq!(
        fs::read_to_string(default.join("remote work")).unwrap(),
        "unsaved changes"
    );
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_creates_one_checkout_for_the_selected_local_head() {
    let local = tempfile::tempdir().unwrap();
    let project = local.path().join("Owner's project");
    fs::create_dir(&project).unwrap();
    git(&project, &["init", "-q", "-b", "topic/café"]);
    fs::write(project.join("tracked"), "committed").unwrap();
    git(&project, &["add", "tracked"]);
    commit(&project);
    let head = git(&project, &["rev-parse", "HEAD"]);
    fs::write(project.join("tracked"), "still local").unwrap();
    fs::write(project.join(".env"), "untracked").unwrap();

    let first = start("caelum-fixture", Some(&project));
    let second = start("caelum-fixture", Some(&project));
    let root = finish(first).unwrap();
    assert_eq!(finish(second).unwrap(), root);
    let root = Path::new(&root);
    assert_eq!(
        root.parent().unwrap(),
        fixture().canonicalize().unwrap().join(".caelum/checkouts")
    );
    assert_eq!(
        git(root, &["rev-parse", "--show-toplevel"]),
        root.to_str().unwrap()
    );
    assert_eq!(git(root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(root, &["branch", "--show-current"]), "topic/café");
    assert_eq!(
        fs::read_to_string(root.join("tracked")).unwrap(),
        "committed"
    );
    assert!(!root.join(".env").exists());
    assert!(git(root, &["remote"]).is_empty());

    // The two checkouts can advance independently. Reusing the managed root
    // must preserve both its commits and its uncommitted files.
    commit(root);
    let remote_head = git(root, &["rev-parse", "HEAD"]);
    git(&project, &["add", "tracked"]);
    commit(&project);
    assert_ne!(git(&project, &["rev-parse", "HEAD"]), remote_head);
    fs::write(root.join("tracked"), "changed remotely").unwrap();
    assert_eq!(
        checkout("caelum-fixture", Some(&project)).unwrap(),
        root.to_str().unwrap()
    );
    assert_eq!(git(root, &["rev-parse", "HEAD"]), remote_head);
    assert_eq!(
        fs::read_to_string(root.join("tracked")).unwrap(),
        "changed remotely"
    );
    assert_eq!(
        fs::read_to_string(project.join("tracked")).unwrap(),
        "still local"
    );

    let linked = local.path().join("linked");
    git(
        &project,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            linked.to_str().unwrap(),
            "HEAD",
        ],
    );
    let linked_root = checkout("caelum-fixture", Some(&linked)).unwrap();
    assert_ne!(root, Path::new(&linked_root));
    assert_eq!(
        git(Path::new(&linked_root), &["rev-parse", "HEAD"]),
        git(&linked, &["rev-parse", "HEAD"])
    );
    assert!(git(Path::new(&linked_root), &["branch", "--show-current"]).is_empty());

    let other = local.path().join("other/Owner's project");
    fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q", "-b", "empty"]);
    let second_root = checkout("caelum-fixture", Some(&other)).unwrap();
    assert_ne!(root, Path::new(&second_root));
    assert_eq!(
        git(Path::new(&second_root), &["branch", "--show-current"]),
        "empty"
    );
    assert!(!Path::new(&second_root).join("tracked").exists());
}

#[test]
#[ignore = "run scripts/dev/smoke_native_workspace.py with the loopback SSH fixture"]
fn native_ssh_seeds_a_detached_sha256_checkout() {
    let local = tempfile::tempdir().unwrap();
    let path = local.path();
    if !Command::new("git")
        .current_dir(path)
        .args(["init", "-q", "--object-format=sha256"])
        .output()
        .unwrap()
        .status
        .success()
    {
        return; // Older Git installations only support SHA-1.
    }
    commit(path);
    git(path, &["checkout", "--detach", "-q"]);
    let root = checkout("caelum-fixture", Some(path)).unwrap();
    assert_eq!(
        git(Path::new(&root), &["rev-parse", "HEAD"]),
        git(path, &["rev-parse", "HEAD"])
    );
    assert!(git(Path::new(&root), &["branch", "--show-current"]).is_empty());
}
