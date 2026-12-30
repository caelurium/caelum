use super::*;
use crate::application::{
    AutoResume, AutoResumeReason, Command, Event, Provider, QueuedPrompt, Reply, Scope,
    WaitingResume, Workspace,
};
use caelum_protocol::ProjectInfo;
use serde_json::json;

fn sample() -> Snapshot {
    let mut app = Workspace::default();
    app.preferences.theme = "dark".into();
    app.home.draft.text = "home draft".into();
    for (name, provider) in [("missing", Provider::OpenCode), ("other", Provider::Codex)] {
        let project = format!("/absent-volume/{name}");
        app.projects.push(ProjectInfo {
            name: name.into(),
            path: project.clone(),
        });
        let i = app.new_session(Scope { project, provider });
        app.sessions[i].draft = format!("{name} draft");
        app.sessions[i].remote_id = Some(format!("link-{name}"));
    }
    app.snapshot()
}

#[test]
fn rotation_is_private_bounded_and_keeps_the_unmodified_migration_input() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store(temp.path().join("work.json"));
    let mut legacy = serde_json::to_value(sample()).unwrap();
    legacy["preferences"]["blackBackgrounds"] = true.into();
    let original = serde_json::to_vec_pretty(&legacy).unwrap();
    fs::write(&store.0, &original).unwrap();
    let mut state = store.load_workspace().unwrap().unwrap();
    for n in 0..20 {
        state.home.text = format!("snapshot {n}");
        store.retain(&state.validated_bytes().unwrap(), n).unwrap();
    }
    let dir = store.recovery_dir();
    assert_eq!(fs::read(dir.join(MIGRATION)).unwrap(), original);
    assert_eq!(store.copies().unwrap().len(), HISTORY + 2);
    assert!(store
        .recovery_copies()
        .unwrap()
        .iter()
        .any(|s| s.before_migration));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        for file in store.copies().unwrap() {
            assert_eq!(
                file.path.metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
    fs::write(dir.join(LATEST), b"{").unwrap();
    for copy in store.recovery_copies().unwrap() {
        assert!(!copy.path.ends_with(LATEST));
        copy.preview().unwrap();
    }
}

#[test]
fn damaged_future_and_empty_files_never_become_last_good() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store(temp.path().join("work.json"));
    let mut good = sample();
    store.save(&good).unwrap();
    let latest = store.recovery_dir().join(LATEST);
    let before = fs::read(&latest).unwrap();
    let mut settings = Workspace::default().snapshot();
    settings.preferences.theme = "light".into();
    store.save(&settings).unwrap();
    assert_eq!(store.recovery_copies().unwrap().len(), 2);
    store.save(&Workspace::default().snapshot()).unwrap();
    good.version = 9;
    assert!(store.save(&good).is_err());
    good.version = 1;
    good.sessions[0].reading = f32::NAN;
    assert!(store.save(&good).is_err());
    for bytes in [
        b"".as_slice(),
        b"{",
        b"not JSON",
        br#"{"version":9,"differentFormat":true}"#,
    ] {
        fs::write(&store.0, bytes).unwrap();
        assert!(store.load_workspace().is_err());
        assert!(RecoveryPreview::read(&store.0).is_err());
        assert_eq!(fs::read(&store.0).unwrap(), bytes);
        assert_eq!(fs::read(&latest).unwrap(), before);
    }
    fs::remove_file(&store.0).unwrap();
    assert!(store.load_workspace().is_err());
    assert!(store
        .recovery_copies()
        .unwrap()
        .iter()
        .any(|s| s.preview().unwrap().drafts == 3));
}

#[test]
fn interrupted_restore_keeps_primary_and_ignores_uncommitted_files() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store(temp.path().join("work.json"));
    let candidate = RecoveryPreview::new(sample());
    let old = b"damaged original";
    fs::write(&store.0, old).unwrap();
    // Unable to make the original durable: replacement must not start.
    fs::write(store.recovery_dir(), b"blocked").unwrap();
    assert!(store.restore(&candidate).is_err());
    assert_eq!(fs::read(&store.0).unwrap(), old);
    fs::remove_file(store.recovery_dir()).unwrap();
    let dir = store.private_dir().unwrap();
    // Simulate death after preservation but before the atomic rename.
    fs::write(dir.join("original-interrupted.json"), old).unwrap();
    fs::write(temp.path().join(".tmpInterrupted"), b"{").unwrap();
    fs::write(
        dir.join(".tmpBackup"),
        candidate.state.validated_bytes().unwrap(),
    )
    .unwrap();
    assert!(store.load_workspace().is_err());
    assert!(store.recovery_copies().unwrap().is_empty());
    let preserved = store.restore(&candidate).unwrap().unwrap();
    assert_eq!(fs::read(preserved).unwrap(), old);
    assert_eq!(store.load_workspace().unwrap().unwrap(), candidate.state);
}

#[test]
fn missing_mount_and_offline_provider_keep_unrelated_work_and_exact_ownership() {
    let temp = tempfile::tempdir().unwrap();
    let mut state = sample();
    let old = state.projects[0].path.clone();
    state.home.project = Some(old.clone());
    state.home.provider = Some(Provider::OpenCode);
    state.remembered_checkouts.insert(old.clone(), 0);
    state
        .preferences
        .files
        .entry(old.clone())
        .or_default()
        .tabs
        .push("README.md".into());
    state.preferences.pinned_projects.push(old.clone());
    state
        .project_roots
        .insert(state.projects[1].path.clone(), old.clone());
    let other = state.sessions[1].clone();
    let mut unlinked = state.sessions[0].clone();
    unlinked.remote_id = None;
    state.sessions.push(unlinked);
    let mut preview = RecoveryPreview::new(state);
    assert!(preview.missing.contains(&old));
    assert!(preview.locate(&old, &temp.path().join("absent")).is_err());
    preview.locate(&old, temp.path()).unwrap();
    preview.use_for_drafts(Provider::OpenCode, Provider::Codex);
    let new = temp
        .path()
        .canonicalize()
        .unwrap()
        .to_str()
        .unwrap()
        .to_owned();
    let state = preview.snapshot();
    assert_eq!(state.projects[0].path, new);
    assert_eq!(state.home.project.as_ref(), Some(&new));
    assert_eq!(state.home.provider, Some(Provider::Codex));
    assert_eq!(state.remembered_checkouts[&new], 0);
    assert_eq!(state.preferences.files[&new].tabs, ["README.md"]);
    assert_eq!(state.project_roots[&other.scope.project], new);
    assert_eq!(state.sessions[0].scope.project, new);
    assert_eq!(state.sessions[0].scope.provider, Provider::OpenCode);
    assert_eq!(state.sessions[0].remote_id.as_deref(), Some("link-missing"));
    assert_eq!(state.sessions[1], other);
    assert_eq!(state.sessions[2].scope.provider, Provider::Codex);
    assert_eq!(state.sessions[2].draft, "missing draft");
}

#[test]
fn locate_relinks_saved_bindings_and_groups_even_for_closed_projects() {
    use crate::application::{Access, Binding, ProjectGroup};

    let temp = tempfile::tempdir().unwrap();
    let old = temp.path().join("missing").to_str().unwrap().to_owned();
    let mut state = sample();
    let binding = Binding {
        worktree: old.clone(),
        access: Access::Read,
    };
    state.sessions[0].projects = Some(vec![binding.clone()]);
    state.preferences.project_groups.insert(
        "saved".into(),
        ProjectGroup {
            worktree: old.clone(),
            projects: vec![binding],
        },
    );
    let mut preview = RecoveryPreview::new(state);
    preview.locate(&old, temp.path()).unwrap();
    let new = temp.path().canonicalize().unwrap();
    let group = &preview.snapshot().preferences.project_groups["saved"];
    assert_eq!(group.worktree, new.to_str().unwrap());
    assert_eq!(group.projects[0].worktree, group.worktree);
    assert_eq!(group.projects[0].access, Access::Read);
    assert_eq!(
        preview.snapshot().sessions[0].projects.as_ref(),
        Some(&group.projects)
    );
}

#[test]
fn recovery_disarms_due_timers_and_preserves_unconfirmed_work_across_restart() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store(temp.path().join("work.json"));
    let mut state = sample();
    let prompt = |text: &str| QueuedPrompt {
        text: text.into(),
        skills: vec![],
        options: Default::default(),
        provider_command: false,
    };
    state.sessions[0].pending_submission = Some(prompt("possibly sent"));
    state.sessions[0].queue.push(prompt("later"));
    state.sessions[0].auto_resume = AutoResume::Waiting(WaitingResume {
        attempt: 1,
        reason: AutoResumeReason::Offline,
        resume_at_ms: 1,
        retries: 0,
        detail: "offline".into(),
    });
    state.preferences.weekly_worktree_cleanup = true;
    state
        .preferences
        .trusted_worktree_setup
        .insert("/project".into(), "do not run".into());
    store.save(&state).unwrap();
    fs::write(&store.0, br#"{"version":20}"#).unwrap();
    let preview = store.recovery_copies().unwrap()[0].preview().unwrap();
    assert_eq!((preview.links, preview.drafts, preview.queued), (2, 3, 2));
    let original = store.restore(&preview).unwrap().unwrap();
    assert_eq!(fs::read(original).unwrap(), br#"{"version":20}"#);
    for first in [true, false] {
        let state = store.load_workspace().unwrap().unwrap();
        assert_eq!(state.recovered, first);
        let mut app = Workspace::default();
        app.enable_store(store.0.clone());
        let (load, _) = app.commands().pop().unwrap();
        app.apply(Event::Completed(
            load,
            Ok(Reply::Snapshot(Some(Box::new(state)))),
        ));
        assert!(app.restored());
        assert_eq!(app.home.draft.text, "home draft");
        assert!(app.preferences.trusted_worktree_setup.is_empty());
        assert!(!app.preferences.weekly_worktree_cleanup);
        assert_eq!(
            app.sessions[0].queue,
            [prompt("possibly sent"), prompt("later")]
        );
        assert!(app.sessions[0].queue_paused());
        assert_eq!(app.poll_auto_resume(u64::MAX).resumed, 0);
        let commands = app.commands();
        assert!(commands
            .iter()
            .all(|(_, c)| matches!(c, Command::Save(..) | Command::BranchDetails(..))));
        app.flush().unwrap();
    }
}

#[test]
fn portable_export_retains_drafts_and_links_without_history_or_credentials() {
    let temp = tempfile::tempdir().unwrap();
    let mut data = serde_json::to_value(sample()).unwrap();
    let s = &mut data["sessions"][0];
    let chat = json!({"messages":[{"assistant":"private-history"}],"clipped":false});
    s["native_handoff"] = json!({"id":"h","title":"topic","chat":chat});
    s["previous_threads"] = json!([{"key":{"scope":s["scope"],"id":"linked"},"context":chat}]);
    s["brief"] = json!({"entry":"private-summary","progress":"private-history"});
    s["inbox"] = json!([{"id":"q","text":"private-inbox"}]);
    data["credentials"] = json!({"key":"private-key"});
    data["remote"]["checkouts"]["vm"] = json!({
        "source":{"project":"/local","account":"alice","base":"main","repository":"https://alice:private-password@example.org/project?token=private-secret"},
        "phase":{"Create":{"token":"private-token","branch":"main","size":"Standard"}},
        "thread":{"draft":"VM draft","conversation":"chat-id","cursor":"private-cursor","turn":"Idle",
            "lines":[{"speaker":"You","text":"private-history","partial":false}]},
        "other_threads":[{"draft":"parked","continued":{"id":"prior","title":"prior","chat":chat},"lines":[],"turn":"Idle"}]
    });
    let path = temp.path().join("source.json");
    fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
    let preview = RecoveryPreview::read(&path).unwrap();
    let out = temp.path().join("portable.json");
    preview.export(&out).unwrap();
    assert!(preview.export(&path).is_err());
    assert!(!fs::read_to_string(&out).unwrap().contains("private-"));
    let imported = RecoveryPreview::read(&out).unwrap();
    assert_eq!(imported.snapshot().home.text, "home draft");
    assert_eq!(imported.snapshot().sessions[0].draft, "missing draft");
    assert_eq!(imported.snapshot().preferences.theme, "dark");
    assert_eq!(imported.links, preview.links);
    let vm = &imported.snapshot().remote.checkouts["vm"];
    assert_eq!(vm.thread.draft, "VM draft");
    assert_eq!(vm.other_threads[0].draft, "parked");
    assert_eq!(vm.thread.conversation(), Some("chat-id"));
}
