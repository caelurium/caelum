use super::*;
use crate::application::{
    composer, split_context, Command, Event, Provider, Reply, Scope, Snapshot, Task, TaskReply,
    Workspace,
};
use std::fs;

#[test]
fn recognizes_only_supported_github_destinations() {
    for (suffix, expected) in [
        ("pull/12/files#diff-1", "PR · example/repo#12"),
        ("issues/7?view=1#comment", "Issue · example/repo#7"),
        ("actions/runs/123/", "Actions · example/repo run #123"),
        (
            "actions/runs/123/job/456#step:2:1",
            "Actions · example/repo job #456",
        ),
    ] {
        assert_eq!(
            label(&format!("https://github.com/example/repo/{suffix}")).as_deref(),
            Some(expected)
        );
    }
    for text in [
        "normal text",
        "Fix src/lib.rs:2 while editing\nplease",
        "See https://github.com/example/repo/issues/7",
        "https://github.com.example.org/example/repo/pull/1",
        "https://user@github.com/example/repo/pull/1",
        "https://github.com/example/../pull/1",
        "https://github.com/example/repo/issues/0",
        "https://github.com/example/repo/actions/runs/1/job/nope",
    ] {
        assert_eq!(label(text), None, "{text}");
    }
}

#[test]
fn extracts_rust_js_python_and_go_frames_at_the_reported_lines() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let trace = "thread 'main' panicked at src/lib.rs:42:9:\n at src/main.rs:12:3\n";
    for (text, paths) in [
        (trace, vec![("src/lib.rs", 42), ("src/main.rs", 12)]),
        ("TypeError: Missing name\n  at render (src/Card.tsx:19:5)\n  at src/index.js:4:1", vec![("src/Card.tsx", 19), ("src/index.js", 4)]),
        ("Traceback (most recent call last):\n  File \"src/my server.py\", line 8, in main\nValueError: boom", vec![("src/my server.py", 8)]),
        ("goroutine 1 [running]:\nmain.main()\n  src/main.go:9 +0x42", vec![("src/main.go", 9)]),
    ] {
        for (path, line) in &paths {
            let file = root.join(path);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, format!("{}source marker\n", "prior line\n".repeat(line - 1))).unwrap();
        }
        let attachment = local(root.to_str().unwrap(), text).unwrap();
        for (path, line) in paths {
            assert!(attachment.content.contains(&format!("### {path}:{line}")));
            assert!(attachment.content.contains(&format!("> {line:>5} | source marker")));
        }
    }
}

#[test]
fn reads_only_checkout_lines_even_with_absolute_links_and_symlink_escapes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("repo");
    fs::create_dir(&root).unwrap();
    let outside = dir.path().join("private.rs");
    fs::write(&outside, "external marker\n").unwrap();
    let inside = root.join("app.rs");
    fs::write(&inside, "inside marker\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, root.join("link.rs")).unwrap();
    let trace = format!(
        "Error:\n at ../private.rs:1\n at {}:1\n at link.rs:1\n at {}:1\n at app.rs:{}",
        outside.display(),
        inside.display(),
        usize::MAX
    );
    let attachment = local(root.to_str().unwrap(), &trace).unwrap();
    assert!(attachment.content.contains(">     1 | inside marker"));
    assert!(!attachment.content.contains("external marker"));
    assert_eq!(attachment.path, "Stack trace · app.rs:1");
}

#[test]
fn snapshots_preserve_plain_fallback_in_flight_and_round_trip_on_send() {
    let url = "https://github.com/example/repo/pull/12/files#diff-1";
    for provider in Provider::ALL {
        let mut app = Workspace::default();
        let i = app.new_session(Scope {
            provider,
            project: "checkout".into(),
        });
        let before = "Review café: ";
        app.sessions[i].draft = format!("{before}{url}");
        app.sessions[i].offer_paste(before.len(), url);
        app.hydrate_paste(i);
        let request = app
            .commands()
            .into_iter()
            .find_map(|(id, cmd)| {
                matches!(cmd, Command::Task(Task::HydratePaste { .. })).then_some(id)
            })
            .unwrap();
        assert_eq!(app.snapshot().sessions[i].draft, format!("{before}{url}"));
        app.sessions[i].draft.push_str(" please");
        let chip = snapshot(
            "PR · example/repo#12 · Sample".into(),
            "Review: looks good".into(),
            false,
        );
        app.apply(Event::Completed(
            request,
            Ok(Reply::Task(TaskReply::Hydrated(chip.clone()))),
        ));
        let saved: Snapshot =
            serde_json::from_slice(&serde_json::to_vec(&app.snapshot()).unwrap()).unwrap();
        assert_eq!(
            saved.sessions[i].attachments.as_slice(),
            std::slice::from_ref(&chip)
        );
        let draft = format!("{before} please");
        assert_eq!(saved.sessions[i].draft, draft);
        app.sessions[i].conversation.set_working(true);
        assert!(app.send(i, draft.clone()));
        let prompt = &app.sessions[i].queue[0].text;
        assert_eq!(split_context(prompt), (draft.as_str(), vec![chip.clone()]));
        assert_eq!(composer::provider_prompt(prompt), (prompt.clone(), vec![]));
        assert_eq!(composer::command_text(prompt), *prompt);
    }
}
