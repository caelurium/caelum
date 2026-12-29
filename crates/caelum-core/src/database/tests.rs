use super::{migrations::CURRENT_SCHEMA_VERSION, *};
use caelum_protocol::ProjectInfo;
use tempfile::tempdir;

fn project(path: &str, name: &str) -> ProjectInfo {
    ProjectInfo {
        name: name.to_owned(),
        path: path.to_owned(),
    }
}

fn changes(database: &WorkspaceDatabase) -> u64 {
    database
        .call(|connection| Ok(connection.total_changes()))
        .unwrap()
}

#[test]
fn session_sync_only_changes_the_requested_set_and_keeps_selection() {
    let db = WorkspaceDatabase::open(":memory:").unwrap();
    for path in ["/one", "/two"] {
        db.remember_project(&project(path, path)).unwrap();
        db.select_session(path, "codex", Some("selected")).unwrap();
    }
    db.select_session("/one", "opencode", Some("other"))
        .unwrap();
    let ids = ["selected".into(), "z".into(), "a\0\"λ".into(), "z".into()];
    let before = changes(&db);
    db.sync_sessions("/one", "codex", &ids).unwrap();
    db.sync_sessions("/one", "codex", &ids).unwrap();
    assert_eq!(changes(&db) - before, 2);
    let snapshot = db.restore().unwrap();
    assert_eq!(
        snapshot.projects[1].codex_session_ids,
        ["selected", "a\0\"λ", "z"]
    );

    db.sync_sessions("/one", "codex", &["z".into(), "new".into()])
        .unwrap();
    assert_eq!(changes(&db) - before, 5);
    db.sync_sessions("/one", "codex", &[]).unwrap();
    let snapshot = db.restore().unwrap();
    let one = &snapshot.projects[1];
    assert!(one.codex_session_ids.is_empty());
    assert_eq!(one.codex_session_id.as_deref(), Some("selected"));
    assert_eq!(one.opencode_session_ids, ["other"]);
    assert_eq!(snapshot.projects[0].codex_session_ids, ["selected"]);
    db.remove_session("/one", "codex", "selected").unwrap();
    assert_eq!(db.restore().unwrap().projects[1].codex_session_id, None);
    assert!(matches!(
        db.sync_sessions("/missing", "codex", &[]),
        Err(DatabaseError::UnknownProject(_))
    ));
}

#[test]
fn repeated_project_and_branch_observations_do_not_rewrite_rows() {
    let db = WorkspaceDatabase::open(":memory:").unwrap();
    db.remember_project(&project("/one", "one")).unwrap();
    db.set_active_project(Some("/one")).unwrap();
    for branch in [Some("main"), None] {
        db.record_session_branch("/one", "codex", "id", branch)
            .unwrap();
        let before = changes(&db);
        db.set_provider("/one", "codex").unwrap();
        db.set_active_project(Some("/one")).unwrap();
        db.record_session_branch("/one", "codex", "id", branch)
            .unwrap();
        assert_eq!(changes(&db), before);
    }
    assert!(matches!(
        db.set_provider("/missing", "codex"),
        Err(DatabaseError::UnknownProject(_))
    ));
}

#[test]
fn worktree_removal_matches_components_and_invalid_close_rolls_back() {
    let db = WorkspaceDatabase::open(":memory:").unwrap();
    let root = project("/root", "root");
    for path in ["/checkout", "/checkout/nested", "/checkout-two"] {
        db.remember_worktree(&root, &project(path, path)).unwrap();
    }
    db.set_active_project(Some("/checkout")).unwrap();
    let before = db.restore().unwrap();
    assert!(matches!(
        db.close_project("/root", Some("/checkout")),
        Err(DatabaseError::UnknownProject(_))
    ));
    assert_eq!(db.restore().unwrap(), before);
    db.remove_worktree("/checkout").unwrap();
    let snapshot = db.restore().unwrap();
    assert_eq!(snapshot.active_project_path.as_deref(), Some("/root"));
    assert_eq!(snapshot.projects.len(), 2);
    assert_eq!(snapshot.projects[0].project.path, "/checkout-two");
    assert_eq!(snapshot.projects[0].root_path.as_deref(), Some("/root"));
    assert_eq!(snapshot.projects[1].project, root);
    assert_eq!(snapshot.projects[1].selected_worktree_path, None);
}

#[test]
fn fresh_database_migrates_on_concurrent_opens_and_can_be_reopened() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("state/workspace.sqlite3");
    let ready = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        for _ in 0..2 {
            scope.spawn(|| {
                ready.wait();
                let database = WorkspaceDatabase::open(&path).unwrap();
                assert!(database.restore().unwrap().projects.is_empty());
            });
        }
    });

    let database = WorkspaceDatabase::open(&path).unwrap();
    assert!(database.restore().unwrap().projects.is_empty());
    let connection = Connection::open(&path).unwrap();
    let version = connection
        .pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
        .unwrap();
    assert_eq!(version, CURRENT_SCHEMA_VERSION);
}

#[test]
fn v5_branches_seed_scoped_history_and_keep_earlier_branches_after_restart() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let database = WorkspaceDatabase::open(&path).unwrap();
    for (path, provider, branch) in [
        ("/work/one", "codex", Some("feature/legacy")),
        ("/work/one", "opencode", None),
        ("/work/two", "codex", Some("feature/other")),
    ] {
        database
            .record_session_branch(path, provider, "same-id", branch)
            .unwrap();
    }
    database
        .call(|connection| {
            connection
                .execute_batch("DROP TABLE session_branch_history; PRAGMA user_version = 5;")?;
            Ok(())
        })
        .unwrap();
    drop(database);

    let database = WorkspaceDatabase::open(&path).unwrap();
    assert_eq!(
        database
            .session_branch("/work/one", "codex", "same-id")
            .unwrap(),
        Some(SessionBranchHistory {
            branch: Some("feature/legacy".into()),
            branches: vec!["feature/legacy".into()],
        })
    );
    for branch in [Some("feature/second"), Some("feature/legacy"), None] {
        database
            .record_session_branch("/work/one", "codex", "same-id", branch)
            .unwrap();
    }
    drop(database);

    let database = WorkspaceDatabase::open(&path).unwrap();
    assert_eq!(
        database
            .session_branch("/work/one", "codex", "same-id")
            .unwrap(),
        Some(SessionBranchHistory {
            branch: None,
            branches: vec!["feature/legacy".into(), "feature/second".into()],
        })
    );
    assert_eq!(
        database
            .session_branch("/work/one", "opencode", "same-id")
            .unwrap(),
        Some(SessionBranchHistory {
            branch: None,
            branches: vec![]
        })
    );
    assert_eq!(
        database
            .session_branch("/work/two", "codex", "same-id")
            .unwrap(),
        Some(SessionBranchHistory {
            branch: Some("feature/other".into()),
            branches: vec!["feature/other".into()],
        })
    );
    assert_eq!(
        database
            .session_branch("/work/one", "codex", "unknown")
            .unwrap(),
        None
    );
}

#[test]
fn reports_unavailable_storage_without_panicking() {
    let directory = tempdir().unwrap();
    let blocking_file = directory.path().join("not-a-directory");
    fs::write(&blocking_file, "occupied").unwrap();

    let result = WorkspaceDatabase::open(blocking_file.join("workspace.sqlite3"));
    assert!(matches!(result, Err(DatabaseError::CreateDirectory { .. })));
}

#[test]
fn version_one_database_upgrades_without_losing_projects() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE projects (
                path TEXT PRIMARY KEY NOT NULL,
                name TEXT NOT NULL,
                is_open INTEGER NOT NULL DEFAULT 1 CHECK (is_open IN (0, 1)),
                open_order INTEGER NOT NULL DEFAULT 0,
                last_opened_at INTEGER NOT NULL,
                provider TEXT NOT NULL DEFAULT 'codex' CHECK (provider IN ('codex', 'opencode'))
             );
             INSERT INTO projects (path, name, is_open, open_order, last_opened_at, provider)
                VALUES ('/work/kept', 'kept', 1, 0, 10, 'opencode');
             PRAGMA user_version = 1;",
        )
        .unwrap();
    drop(connection);

    let database = WorkspaceDatabase::open(&path).unwrap();
    let snapshot = database.restore().unwrap();
    assert_eq!(snapshot.projects.len(), 1);
    assert_eq!(snapshot.projects[0].project.path, "/work/kept");
    assert_eq!(snapshot.projects[0].provider, "opencode");
    assert_eq!(snapshot.projects[0].opencode_session_id, None);
}

#[test]
fn legacy_v2_session_timestamps_migrate_without_losing_metadata() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let database = WorkspaceDatabase::open(&path).unwrap();
    database
        .remember_project(&project("/work/kept", "kept"))
        .unwrap();
    database
        .select_session("/work/kept", "opencode", Some("ses_kept"))
        .unwrap();
    database.set_active_project(Some("/work/kept")).unwrap();
    let legacy_schema = "DROP TABLE session_branch_history;
         DROP TABLE session_branches;
         DROP TABLE sessions;
         CREATE TABLE sessions (
            project_path TEXT NOT NULL REFERENCES projects(path) ON DELETE CASCADE,
            provider TEXT NOT NULL CHECK (provider IN ('codex', 'opencode')),
            session_id TEXT NOT NULL,
            first_seen_at INTEGER NOT NULL,
            last_opened_at INTEGER NOT NULL,
            local_label TEXT,
            PRIMARY KEY (project_path, provider, session_id)
         );
         CREATE INDEX sessions_recent_idx ON sessions(project_path, provider, last_opened_at DESC);
         INSERT INTO sessions VALUES ('/work/kept', 'opencode', 'ses_kept', 10, 20, 'Keep this label');
         DROP INDEX project_root_idx;
         ALTER TABLE projects DROP COLUMN root_path;
         ALTER TABLE projects DROP COLUMN selected_worktree_path;
         PRAGMA user_version = 2;";
    database
        .call(move |connection| {
            connection.execute_batch(legacy_schema)?;
            Ok(())
        })
        .unwrap();
    let sessions = ["ses_kept".into(), "ses_new".into()];
    assert!(database
        .sync_sessions("/work/kept", "opencode", &sessions)
        .is_err());
    drop(database);

    let database = WorkspaceDatabase::open(&path).unwrap();
    database
        .sync_sessions("/work/kept", "opencode", &sessions)
        .unwrap();
    let snapshot = database.restore().unwrap();
    assert_eq!(snapshot.active_project_path.as_deref(), Some("/work/kept"));
    assert_eq!(
        snapshot.projects[0].opencode_session_id.as_deref(),
        Some("ses_kept")
    );
    let connection = Connection::open(&path).unwrap();
    let kept: (i64, i64, String) = connection.query_row(
        "SELECT first_seen_at, last_opened_at, local_label FROM sessions WHERE session_id = 'ses_kept'", [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    ).unwrap();
    assert_eq!(kept, (10, 20, "Keep this label".into()));
    let opened: Option<i64> = connection
        .query_row(
            "SELECT last_opened_at FROM sessions WHERE session_id = 'ses_new'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(opened, None);
    database
        .select_session("/work/kept", "opencode", Some("ses_new"))
        .unwrap();
    drop(database);
    let reopened = WorkspaceDatabase::open(&path).unwrap();
    assert_eq!(
        reopened.restore().unwrap().projects[0]
            .opencode_session_id
            .as_deref(),
        Some("ses_new")
    );
}

#[test]
fn restores_open_projects_providers_and_selected_session_ids() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let database = WorkspaceDatabase::open(&path).unwrap();
    database
        .remember_project(&project("/work/one", "one"))
        .unwrap();
    database
        .remember_project(&project("/work/two", "two"))
        .unwrap();
    database.set_provider("/work/one", "opencode").unwrap();
    database
        .select_session("/work/one", "codex", Some("thread-1"))
        .unwrap();
    database
        .select_session("/work/one", "opencode", Some("session-1"))
        .unwrap();
    database.set_active_project(Some("/work/one")).unwrap();

    let snapshot = database.restore().unwrap();
    assert_eq!(snapshot.active_project_path.as_deref(), Some("/work/one"));
    assert_eq!(snapshot.projects[0].project.path, "/work/two");
    let first = snapshot
        .projects
        .iter()
        .find(|entry| entry.project.path == "/work/one")
        .unwrap();
    assert_eq!(first.provider, "opencode");
    assert_eq!(first.codex_session_id.as_deref(), Some("thread-1"));
    assert_eq!(first.opencode_session_id.as_deref(), Some("session-1"));
    assert_eq!(first.codex_session_ids, ["thread-1"]);
    assert_eq!(first.opencode_session_ids, ["session-1"]);

    let connection = Connection::open(&path).unwrap();
    let history_table_exists = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'conversation_history')",
            [],
            |row| row.get::<_, bool>(0),
        )
        .unwrap();
    assert!(!history_table_exists);
}

#[test]
fn session_branches_accept_antigravity_provider() {
    let directory = tempdir().unwrap();
    let path = directory.path().join("workspace.sqlite3");
    let database = WorkspaceDatabase::open(&path).unwrap();
    database
        .record_session_branch("/work/one", "antigravity", "acp-1", Some("feat/acp"))
        .unwrap();
    drop(database);

    let reopened = WorkspaceDatabase::open(&path).unwrap();
    assert_eq!(
        reopened
            .session_branch("/work/one", "antigravity", "acp-1")
            .unwrap(),
        Some(SessionBranchHistory {
            branch: Some("feat/acp".into()),
            branches: vec!["feat/acp".into()],
        })
    );
}
