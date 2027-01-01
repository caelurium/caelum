use super::*;
use crate::application::{Conversation, Provider, Scope, Workspace};
use serde_json::json;

fn history(items: Value) -> Vec<Entry> {
    let mut c = Conversation::default();
    c.history(
        Provider::Codex,
        &[json!({"id":"turn","status":"completed","items":items})],
        false,
    );
    c.entries
}

#[test]
fn codex_read_actions_keep_the_original_invocation_and_openable_paths() {
    let actions = json!([
        {"type":"read","name":"lib.rs","path":"/repo/src/lib.rs","command":"cat src/lib.rs"},
        {"type":"read","name":"main.rs","path":"/repo/src/main.rs","command":"cat src/main.rs"}
    ]);
    let entries = history(json!([{
        "type":"commandExecution","id":"read","cwd":"/repo","commandActions":actions,
        "command":["/bin/zsh","-lc","cat src/lib.rs src/main.rs"],"aggregatedOutput":"fn main() {}"
    }]));
    let entry = &entries[0];
    assert_eq!(entry.input, "/bin/zsh -lc cat src/lib.rs src/main.rs");
    assert_eq!(entry.metadata["commandActions"], actions);
    let tool = Tool::from_entry(entry, 0);
    assert_eq!(tool.name, "Read");
    assert_eq!(tool.summary, "src/lib.rs, src/main.rs");
    assert_eq!(tool.paths, ["/repo/src/lib.rs", "/repo/src/main.rs"]);
    assert_eq!(tool.command.as_deref(), Some("cat src/lib.rs src/main.rs"));
    assert_eq!(tool.output, "fn main() {}");
    assert_eq!(
        running_step(entry, "/repo"),
        "Reading src/lib.rs, src/main.rs"
    );
    assert_eq!(running_step(entry, "/other"), "Reading a file");
}

#[test]
fn codex_only_folds_fully_understood_actions_as_exploration() {
    for (actions, name, summary, running) in [
        (
            json!([{"type":"read","name":"Cargo.toml"}]),
            "Read",
            "Cargo.toml",
            "Reading Cargo.toml",
        ),
        (
            json!([{"type":"search","query":"fn timer","path":"src"}]),
            "Search",
            "fn timer",
            "Searching fn timer",
        ),
        (
            json!([{"type":"listFiles","path":"src"}]),
            "Search",
            "src",
            "Searching src",
        ),
        (
            json!([{"type":"listFiles","path":null}]),
            "Search",
            ".",
            "Searching .",
        ),
        (
            json!([{"type":"read","path":"lib.rs"},{"type":"search","query":"timer"}]),
            "Search",
            "lib.rs, timer",
            "Searching lib.rs, timer",
        ),
        (
            json!([{"type":"read","path":"lib.rs"},{"type":"unknown"}]),
            "Run",
            "git status",
            "Running git status",
        ),
        (
            json!([{"type":"search","query":"item"},{}]),
            "Run",
            "git status",
            "Running git status",
        ),
        (json!([]), "Run", "git status", "Running git status"),
    ] {
        let entries = history(json!([{
            "type":"commandExecution","id":"run","command":"/bin/zsh -lc 'git status'",
            "commandActions":actions
        }]));
        let entry = &entries[0];
        let tool = Tool::from_entry(entry, 0);
        assert_eq!(tool.name, name, "{actions}");
        assert_eq!(tool.summary, summary, "{actions}");
        assert_eq!(running_step(entry, "/repo"), running, "{actions}");
        assert!(tool.paths.is_empty());
    }
}

#[test]
fn codex_previews_show_the_program_while_transcripts_keep_the_inner_arguments() {
    let mut app = Workspace::default();
    let i = app.new_session(Scope {
        provider: Provider::Codex,
        project: "/repo".into(),
    });
    for (id, (command, heading, preview)) in [
        (
            json!(["cargo", "test", "--workspace"]),
            "cargo test --workspace",
            "Running cargo",
        ),
        (
            json!(["/bin/zsh", "-lc", "cargo test"]),
            "cargo test",
            "Running cargo",
        ),
        (
            json!("/bin/bash -lc 'git status'"),
            "git status",
            "Running git",
        ),
        (
            json!("sh -c \"git log --format='%s'\""),
            "git log --format='%s'",
            "Running git",
        ),
        (
            json!(r#"/bin/zsh -lc 'printf '\''%s\n'\'' "$HOME"'"#),
            r#"printf '%s\n' "$HOME""#,
            "Running printf",
        ),
        (
            json!("python3 -c 'print(1)'"),
            "python3 -c 'print(1)'",
            "Running python3",
        ),
        (
            json!("sh -c 'pwd' && whoami"),
            "sh -c 'pwd' && whoami",
            "Running sh",
        ),
    ]
    .into_iter()
    .enumerate()
    {
        app.sessions[i].conversation.apply(
            Provider::Codex,
            "item/started",
            &json!({
                "item":{"type":"commandExecution","id":id.to_string(),"command":command}
            }),
        );
        let session = &app.sessions[i];
        let entry = session.conversation.entries.last().unwrap();
        let tool = Tool::from_entry(entry, 0);
        assert_eq!(tool.name, "Run");
        assert_eq!(tool.summary, heading);
        assert!(tool.input.is_empty() && tool.command.is_none());
        assert_eq!(running_step(entry, "/repo"), format!("Running {heading}"));
        assert_eq!(app.turn_preview(session).text.as_deref(), Some(preview));
        assert_eq!(
            activity(session, false).unwrap().label,
            format!("{preview}…")
        );
    }
}

#[test]
fn codex_shell_setup_is_hidden_in_previews_but_preserved_for_copying() {
    let script = concat!(
        "set -eo pipefail\n",
        "export COPYFILE_DISABLE=1 T=/tmp/foo D=/var/tmp/bar\n",
        "sed -n '192,223p' scripts/export_long.py; git status\n",
    );
    let mut app = Workspace::default();
    let i = app.new_session(Scope {
        provider: Provider::Codex,
        project: "/repo".into(),
    });
    app.sessions[i].conversation.apply(
        Provider::Codex,
        "item/started",
        &json!({"item":{
            "type":"commandExecution","id":"run",
            "command":format!("/bin/zsh -lc {}", shell_words::quote(script))
        }}),
    );
    let session = &app.sessions[i];
    let entry = session.conversation.entries.last().unwrap();
    let tool = Tool::from_entry(entry, 0);
    assert_eq!(tool.summary, "sed -n …");
    assert_eq!(tool.command.as_deref(), Some(script));
    assert_eq!(Tool::heading(entry).command.as_deref(), Some(script));
    assert_eq!(running_step(entry, "/repo"), "Running sed -n …");
    assert_eq!(
        app.turn_preview(session).text.as_deref(),
        Some("Running sed")
    );
}

#[test]
fn codex_long_wrapped_scripts_keep_the_entire_inner_command_for_copying() {
    let script = format!("set -eu\ncargo test\nprintf \"{}\"", "動".repeat(400));
    let entries = history(json!([{
        "type":"commandExecution","id":"run","command":format!("/bin/zsh -lc '{script}'")
    }]));
    let tool = Tool::from_entry(&entries[0], 0);
    assert_eq!(tool.summary, "cargo test …");
    assert_eq!(tool.command.as_deref(), Some(script.as_str()));
    assert_eq!(running_step(&entries[0], "/repo"), "Running cargo");
}

#[test]
fn codex_completions_can_supply_or_omit_actions_without_losing_the_invocation() {
    let mut app = Workspace::default();
    let i = app.new_session(Scope {
        provider: Provider::Codex,
        project: "/repo".into(),
    });
    let actions = json!([{"type":"search","query":"retry","path":"src"}]);
    for (id, initial, final_actions) in [
        ("early", actions.clone(), Value::Null),
        ("late", json!([]), actions.clone()),
    ] {
        app.sessions[i].conversation.apply(Provider::Codex, "item/started", &json!({
            "turnId":"turn","item":{"type":"commandExecution","id":id,"command":["rg","retry","src"],
                "commandActions":initial,"exitCode":null}
        }));
        if id == "early" {
            assert_eq!(
                app.turn_preview(&app.sessions[i]).text.as_deref(),
                Some("Searching retry")
            );
        }
        let c = &mut app.sessions[i].conversation;
        c.apply(Provider::Codex, "item/completed", &json!({
            "turnId":"turn","item":{"type":"commandExecution","id":id,"commandActions":final_actions,
                "exitCode":2,"durationMs":350,"aggregatedOutput":"Invalid pattern"}
        }));
        let entry = c.entries.last().unwrap();
        assert_eq!(entry.metadata["commandActions"], actions);
        assert_eq!(entry.metadata["turnId"], "turn");
        let tool = Tool::from_entry(entry, 0);
        assert_eq!(tool.summary, "retry");
        assert_eq!(tool.command.as_deref(), Some("rg retry src"));
        assert_eq!(tool.failed_exit, Some(2));
        assert_eq!(entry_duration(entry), Some(350));
        assert_eq!(tool.outcome, Outcome::Failure);
    }
    assert_eq!(app.sessions[i].conversation.entries.len(), 2);
}

#[test]
fn codex_refresh_only_keeps_unfinished_work_running() {
    let mut c = Conversation::default();
    c.apply(Provider::Codex, "item/started", &json!({
        "turnId":"turn","item":{"id":"read","type":"commandExecution","command":["cat","src/lib.rs"],
            "commandActions":[{"type":"read","path":"src/lib.rs"}]}
    }));
    c.history(Provider::Codex, &[json!({"id":"turn","status":"inProgress","items":[
        {"id":"read","type":"commandExecution","exitCode":0,"aggregatedOutput":"fn hello() {}"},
        {"id":"web","type":"webSearch","status":"completed","query":"Rust docs"},
        {"id":"run","type":"commandExecution","status":"inProgress","command":["bash","-c","cargo test"]}
    ]})], false);
    assert_eq!(c.entries.len(), 3);
    let read = Tool::from_entry(&c.entries[0], 0);
    assert_eq!(read.name, "Read");
    assert_eq!(read.command.as_deref(), Some("cat src/lib.rs"));
    assert_eq!(read.outcome, Outcome::Success);
    assert_eq!(entry_outcome(&c.entries[1]), Outcome::Success);
    assert_eq!(entry_outcome(&c.entries[2]), Outcome::Running);
    assert_eq!(
        running_step(c.foreground_entry().unwrap(), "/repo"),
        "Running cargo test"
    );
}

#[test]
fn codex_numbered_replay_matches_review_markers_plans_and_mcp_identity() {
    let mut c = Conversation::default();
    let items = [
        json!({"id":"enter","type":"enteredReviewMode","review":"Changes"}),
        json!({"id":"plan","type":"plan","text":"Check the diff"}),
        json!({"id":"a","type":"mcpToolCall","server":"docs","tool":"lookup","arguments":{},"result":"docs"}),
        json!({"id":"b","type":"mcpToolCall","server":"repo","tool":"lookup","arguments":{},"result":"repo"}),
        json!({"id":"exit","type":"exitedReviewMode"}),
    ];
    for item in &items {
        c.apply(
            Provider::Codex,
            "item/completed",
            &json!({"turnId":"turn","item":item}),
        );
    }
    // The history page omits the first call. The second call has the same
    // arguments but must retain its own server and output.
    let mut page = vec![
        items[0].clone(),
        items[1].clone(),
        items[3].clone(),
        items[4].clone(),
    ];
    for (i, item) in page.iter_mut().enumerate() {
        item["id"] = format!("item-{i}").into();
    }
    c.history(
        Provider::Codex,
        &[json!({"id":"turn","status":"completed","items":page})],
        false,
    );
    assert_eq!(c.entries.len(), 5);
    let calls: Vec<_> = c
        .entries
        .iter()
        .filter(|entry| entry.name == "mcpToolCall")
        .collect();
    assert_eq!(calls.len(), 2);
    assert!(calls
        .iter()
        .any(|entry| entry.id == "codex-a" && entry.output == "docs"));
    assert!(calls
        .iter()
        .any(|entry| entry.id == "codex-item-2" && entry.output == "repo"));
}

#[test]
fn codex_image_mcp_and_web_items_have_distinct_targets_and_argument_semantics() {
    let arguments = json!({"path":"remote.txt","command":"lookup","description":"private"});
    let entries = history(json!([
        {"id":"image","type":"imageView","path":"/repo/assets/test image.png"},
        {"id":"mcp","type":"mcpToolCall","server":"docs","tool":"write","arguments":arguments,
            "result":{"content":[{"type":"text","text":"saved"}],"structuredContent":null}},
        {"id":"web","type":"webSearch","query":"123"},
        {"id":"open","type":"webSearch","query":"","action":{"type":"openPage","url":"https://example.com"}}
    ]));
    let image = Tool::from_entry(&entries[0], 0);
    assert_eq!(entries[0].input, "/repo/assets/test image.png");
    assert_eq!(image.name, "Read");
    assert_eq!(image.summary, entries[0].input);
    assert_eq!(image.paths, ["/repo/assets/test image.png"]);
    assert_eq!(
        running_step(&entries[0], "/repo"),
        "Reading assets/test image.png"
    );

    let mcp = Tool::from_entry(&entries[1], 0);
    assert_eq!(entries[1].metadata["server"], "docs");
    assert_eq!(entries[1].metadata["tool"], "write");
    assert_eq!(mcp.name, "MCP");
    assert_eq!(mcp.summary, "docs/write");
    assert_eq!(
        serde_json::from_str::<Value>(&mcp.input).unwrap(),
        arguments
    );
    assert_eq!(mcp.output, "saved");
    assert_eq!(running_step(&entries[1], "/repo"), "Calling docs/write");
    assert!(mcp.paths.is_empty() && turn_files(&entries).is_empty());

    let web = Tool::from_entry(&entries[2], 0);
    assert_eq!(web.name, "Search");
    assert_eq!(web.summary, "123");
    assert_eq!(running_step(&entries[2], "/repo"), "Searching 123");
    let page = Tool::from_entry(&entries[3], 0);
    assert_eq!(page.name, "Fetch");
    assert_eq!(page.summary, "example.com");
    assert_eq!(page.fetch.unwrap().url, "https://example.com");
    assert_eq!(
        tool_detail("webSearch", &json!({"query":"Rust docs"}), None).as_deref(),
        Some("Rust docs")
    );
}

#[test]
fn codex_plans_stream_as_one_expandable_item_and_review_markers_are_status_text() {
    let mut c = Conversation::default();
    for text in ["# Retry timer", "\n\n1. Check the clock."] {
        c.apply(
            Provider::Codex,
            "item/plan/delta",
            &json!({"itemId":"plan","delta":text}),
        );
    }
    assert_eq!(running_step(&c.entries[0], "/repo"), "Planning");
    c.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{"id":"plan","type":"plan"}}),
    );
    let text = "# Retry timer\n\n1. Check the clock.";
    assert_eq!(c.entries.len(), 1);
    assert_eq!(c.entries[0].text, text);
    let entries = history(json!([
        {"id":"plan","type":"plan","text":text},
        {"id":"enter","type":"enteredReviewMode","review":"Pending edits"},
        {"id":"exit","type":"exitedReviewMode"}
    ]));
    for entry in [&c.entries[0], &entries[0]] {
        let plan = Tool::from_entry(entry, 0);
        assert_eq!(plan.name, "Plan");
        assert_eq!(plan.summary, "Retry timer");
        assert_eq!(entry_text(entry), text);
    }
    assert_eq!(entries[1].kind(), EntryKind::Status);
    assert_eq!(
        entry_text(&entries[1]),
        "Entered review mode · Pending edits"
    );
    assert_eq!(entries[2].kind(), EntryKind::Status);
    assert_eq!(entry_text(&entries[2]), "Exited review mode");
}

#[test]
fn codex_file_change_scopes_each_hunk_once_in_provider_order() {
    let fragment = "@@ -1 +1 @@\n-before\n+*** after";
    let full = format!("diff --git a/c b/c\n--- a/c\n+++ b/c\n{fragment}");
    let native = "*** Begin Patch\n*** Update File: d\n@@\n-old\n+new\n*** End Patch";
    let changes = json!([
        {"path":"b","diff":fragment},
        {"path":"a","diff":fragment},
        {"path":"c","diff":full},
        {"path":"d","diff":native}
    ]);
    let entries = history(json!([{"type":"fileChange","id":"edit","changes":changes}]));
    let (tool, counts) = Tool::from_entry_with_changes(&entries[0], 0);
    assert_eq!(tool.name, "Patch");
    assert_eq!(
        tool.patch,
        format!("--- a/b\n+++ b/b\n{fragment}\n--- a/a\n+++ b/a\n{fragment}\n{full}\n{native}")
    );
    assert_eq!(Tool::from_entry(&entries[0], 0).patch, tool.patch);
    assert_eq!((counts.additions, counts.deletions), (4, 4));
    assert!(turn_summary::patch_text(
        &json!([{"path":"empty","diff":""},{"path":"missing"}]),
        None
    )
    .is_empty());
    let files = turn_files(&entries);
    assert_eq!(files.len(), 4);
    assert!(files.iter().all(|file| file.counts() == Some((1, 1))));
}
