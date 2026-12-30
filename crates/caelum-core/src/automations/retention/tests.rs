use super::*;
use crate::automations::{
    model::MAX_RUNS_PER_DEFINITION, store::Store, tests::TempDirectory, AutomationSpec, Trigger,
};
use std::process::Command;

mod worker;

fn git(path: &Path, args: &[&str]) {
    let result = Command::new("git")
        .current_dir(path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .args([
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.com",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

struct Fixture {
    dir: TempDirectory,
    repo: PathBuf,
    root: PathBuf,
    guard: Guard,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDirectory::storage("retained");
        let base = dir.path().canonicalize().unwrap();
        let repo = base.join("project");
        let root = base.join("checkout");
        fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-b", "main"]);
        fs::write(repo.join(".gitignore"), ".env\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-m", "init"]);
        git(
            &repo,
            &["worktree", "add", "--detach", root.to_str().unwrap()],
        );
        let mut store = Store::open(dir.database()).unwrap();
        let definition = store
            .save_definition(
                repo.to_str().unwrap(),
                None,
                AutomationSpec {
                    name: "Audit".into(),
                    prompt: "Review".into(),
                    trigger: Trigger::Manual,
                    policy: Default::default(),
                    provider: Default::default(),
                    target: Default::default(),
                    model: None,
                    effort: None,
                },
                None,
                1,
            )
            .unwrap();
        let run = store.enqueue_manual(&definition, 1).unwrap();
        store.claim_next(2, 4, 1).unwrap().unwrap();
        store
            .retain_checkout(&Record {
                id: run.id.clone(),
                definition: definition.id,
                project: definition.project,
                name: run.name,
                root: root.clone(),
                identity: Some(Identity::capture(&root).unwrap()),
                session: None,
                orphan: false,
                active: true,
            })
            .unwrap();
        store.link_session(&run.id, "session").unwrap();
        store
            .finish_run(&run.id, Ok("ok".into()), Some(&root), Some("session"), 3)
            .unwrap();
        let guard = Guard::default();
        *guard.lock().unwrap() = Some(CheckoutActivity::default());
        Self {
            dir,
            repo,
            root,
            guard,
        }
    }

    fn store(&self) -> Store {
        Store::open(self.dir.database()).unwrap()
    }

    fn scan(&self, request: Request) -> (Vec<RetainedCheckout>, Vec<String>) {
        run(
            self.store().retained().unwrap(),
            self.guard.clone(),
            request,
            |_| Ok(()),
        )
    }

    fn preview(&self) -> Request {
        let entry = self.scan(Request::Inspect).0.pop().unwrap();
        assert_eq!(entry.skip, None);
        assert!(entry.bytes.unwrap() > 0);
        Request::Remove(BTreeMap::from([(entry.id, entry.head.unwrap())]))
    }
}

#[test]
fn inventory_survives_restart_and_definition_deletion_and_only_orphans_expire() {
    let f = Fixture::new();
    assert!(f.scan(Request::Orphans).1.is_empty());
    {
        let mut store = f.store();
        assert!(!store.automatic_cleanup().unwrap());
        store.set_automatic_cleanup(true).unwrap();
        let record = store.retained().unwrap().pop().unwrap();
        store
            .delete_definition(&record.project, &record.definition)
            .unwrap();
    }
    assert!(f.store().automatic_cleanup().unwrap());
    let entry = f.scan(Request::Inspect).0.pop().unwrap();
    assert!(entry.orphan);
    assert_eq!(entry.name, "Audit");
    assert_eq!(entry.project, f.repo.to_string_lossy());
    let (kept, removed) = f.scan(Request::Orphans);
    assert!(kept.is_empty());
    assert_eq!(removed, [entry.id]);
    assert!(!f.root.exists());
    f.store().forget_checkouts(&removed).unwrap();
    assert!(f.store().retained().unwrap().is_empty());
    assert!(f.repo.join(".gitignore").exists());
}

#[test]
fn history_pruning_keeps_ignored_data_and_unreferenced_detached_commits() {
    let f = Fixture::new();
    {
        let mut store = f.store();
        let def = store.all_definitions().unwrap().pop().unwrap();
        for i in 0..MAX_RUNS_PER_DEFINITION {
            let now = 100 + i as i64;
            let run = store.enqueue_manual(&def, now).unwrap();
            store.claim_next(now, 4, 1).unwrap().unwrap();
            store
                .finish_run(&run.id, Ok("ok".into()), None, None, now)
                .unwrap();
        }
    }
    assert!(f.store().retained().unwrap()[0].orphan);
    fs::write(f.root.join(".env"), "private").unwrap();
    assert!(f.scan(Request::Orphans).0[0]
        .skip
        .as_ref()
        .unwrap()
        .contains("ignored"));
    fs::remove_file(f.root.join(".env")).unwrap();
    git(&f.root, &["commit", "--allow-empty", "-m", "valuable"]);
    assert!(f.scan(Request::Orphans).0[0]
        .skip
        .as_ref()
        .unwrap()
        .contains("branch or tag"));
    git(&f.root, &["reset", "--hard", "main"]);
    assert!(f.scan(Request::Orphans).1.is_empty());
    git(&f.root, &["tag", "saved", "HEAD@{1}"]);
    assert_eq!(f.scan(Request::Orphans).1.len(), 1);
}

#[test]
fn confirmation_rechecks_activity_session_drafts_and_work_on_disk() {
    let f = Fixture::new();
    let request = f.preview();
    let mut app = Workspace::default();
    let index = app.new_session(crate::application::Scope {
        project: "another path".into(),
        provider: crate::application::Provider::Codex,
    });
    app.sessions[index].remote_id = Some("session".into());
    *f.guard.lock().unwrap() = CheckoutActivity::capture(&app, std::iter::empty());
    assert!(f.scan(request).1.is_empty());
    app.sessions[index].remote_id = None;
    app.archive(index, true);
    assert!(app.sessions[index].archived());
    app.sessions[index].scope.project = f.root.join("nested").to_string_lossy().into_owned();
    app.sessions[index].draft = "keep".into();
    *f.guard.lock().unwrap() = CheckoutActivity::capture(&app, std::iter::empty());
    assert!(f.scan(Request::Inspect).0[0]
        .skip
        .as_ref()
        .unwrap()
        .contains("draft"));
    *f.guard.lock().unwrap() = Some(CheckoutActivity::default());
    let request = f.preview();
    fs::write(f.root.join("scratch"), "keep").unwrap();
    assert!(f.scan(request).1.is_empty());
    git(&f.root, &["add", "scratch"]);
    assert!(f.scan(Request::Inspect).0[0].skip.is_some());
    assert_eq!(fs::read(f.root.join("scratch")).unwrap(), b"keep");
}

#[test]
fn missing_moved_and_reused_paths_never_grant_ownership() {
    let f = Fixture::new();
    let request = f.preview();
    let moved = f.repo.with_file_name("moved");
    fs::rename(&f.repo, &moved).unwrap();
    assert!(f.scan(request).1.is_empty());
    fs::rename(&moved, &f.repo).unwrap();
    let request = f.preview();
    git(
        &f.repo,
        &[
            "worktree",
            "move",
            f.root.to_str().unwrap(),
            moved.to_str().unwrap(),
        ],
    );
    assert!(f.scan(Request::Inspect).0[0].bytes.is_none());
    git(
        &f.repo,
        &["worktree", "add", "--detach", f.root.to_str().unwrap()],
    );
    assert!(f.scan(request).1.is_empty());
    assert!(f.root.exists() && moved.exists());
}

#[test]
fn detached_commit_created_during_admission_is_kept() {
    let f = Fixture::new();
    let preview = f.preview();
    let (kept, removed) = run(
        f.store().retained().unwrap(),
        f.guard.clone(),
        preview,
        |_| {
            git(&f.root, &["commit", "--allow-empty", "-m", "new work"]);
            Ok(())
        },
    );
    assert!(removed.is_empty());
    assert!(kept[0].skip.as_ref().unwrap().contains("Detached commit"));
    assert!(f.root.exists());
}

#[test]
fn ignored_files_created_during_admission_are_kept() {
    let f = Fixture::new();
    let preview = f.preview();
    let (kept, removed) = run(
        f.store().retained().unwrap(),
        f.guard.clone(),
        preview,
        |_| {
            fs::write(f.root.join(".env"), "private").unwrap();
            Ok(())
        },
    );
    assert!(removed.is_empty());
    assert!(kept[0].skip.as_ref().unwrap().contains("ignored"));
    assert_eq!(fs::read(f.root.join(".env")).unwrap(), b"private");
}

#[test]
fn legacy_paths_and_hidden_index_changes_are_never_disposable() {
    let f = Fixture::new();
    let request = f.preview();
    // Simulate an upgrade from the last version with only a run link.
    rusqlite::Connection::open(f.dir.database())
        .unwrap()
        .execute_batch(
            "DROP TABLE automation_checkouts;
         UPDATE automation_meta SET value = '4' WHERE key = 'schema_version';",
        )
        .unwrap();
    let (entries, removed) = f.scan(request);
    assert!(removed.is_empty());
    assert!(entries[0].skip.as_ref().unwrap().contains("ownership"));
    assert!(f.root.is_dir());

    let f = Fixture::new();
    let request = f.preview();
    git(
        &f.root,
        &["update-index", "--assume-unchanged", ".gitignore"],
    );
    fs::write(f.root.join(".gitignore"), "valuable\n").unwrap();
    assert!(f.scan(request).1.is_empty());
    assert_eq!(fs::read(f.root.join(".gitignore")).unwrap(), b"valuable\n");
}
