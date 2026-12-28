use super::*;
use crate::application::{Conversation, Provider, Scope, Workspace};
use serde_json::json;

fn call(name: &str, input: &str) -> Entry {
    let mut entry = Entry::new("page".into(), EntryKind::Tool, String::new(), false);
    entry.name = name.into();
    entry.input = input.into();
    entry
}

#[test]
fn fetch_aliases_share_one_target_across_transcript_fold_and_live_hints() {
    let url = "https://docs.rs/tokio/latest/tokio/";
    let target = "docs.rs/tokio/latest/tokio";
    for (name, key) in [
        ("webfetch", "url"),
        ("web_fetch", "uri"),
        ("web-fetch", "url"),
        ("webFetch", "href"),
        ("WebFetch", "url"),
        ("fetch", "url"),
        ("fetch_url", "url"),
        ("fetchUrl", "url"),
        ("read_url", "URL"),
        ("read_url_content", "Url"),
    ] {
        let input = json!({(key):url,"description":"Look up the docs","path":"not-a-file"});
        let entry = call(name, &input.to_string());
        assert_eq!(tool_label(&entry), "Fetch", "{name}");
        let tool = Tool::from_entry(&entry, 0);
        assert_eq!(tool.summary, target);
        assert_eq!(tool.fetch.unwrap().url, url);
        assert!(tool.paths.is_empty() && tool.command.is_none());
        assert_eq!(tool_detail(name, &input, None).as_deref(), Some(target));
        assert_eq!(tool_action(name, None), "Fetching a page");
        assert_eq!(
            tool_action(name, Some(target)),
            format!("Fetching {target}")
        );
        assert_eq!(running_step(&entry, "/repo"), format!("Fetching {target}"));
    }
}

#[test]
fn summaries_keep_the_host_port_and_unicode_path_but_not_private_url_components() {
    for (url, target) in [
        ("http://localhost:8888/", "localhost:8888"),
        (
            "HTTPs://example.org:8443/日本語/🦀/",
            "example.org:8443/日本語/🦀",
        ),
        (
            "https://user:password@host/@project/?token=private#part",
            "host/@project",
        ),
        ("https://example.org/a%20b", "example.org/a%20b"),
    ] {
        let entry = call("webFetch", url);
        let tool = Tool::from_entry(&entry, 0);
        assert_eq!(tool.summary, target);
        assert_eq!(running_step(&entry, ""), format!("Fetching {target}"));
        assert_eq!(tool.fetch.unwrap().url, url);
    }
    let url = format!(
        "https://site.org/{}/?q={}",
        "界".repeat(100),
        "x".repeat(4096)
    );
    let input = json!({"url":url});
    let tool = Tool::from_entry(&call("webfetch", &input.to_string()), 0);
    assert!(tool.summary.starts_with("site.org/界") && tool.summary.ends_with('…'));
    assert!(tool.summary.chars().count() <= 81);
    assert_eq!(tool_detail("webfetch", &input, None), Some(tool.summary));
    assert_eq!(tool.fetch.unwrap().url, url);
    assert_eq!(
        tool_detail(
            "webfetch",
            &json!({"url":"//user:secret@host/docs/?key=private"}),
            None
        )
        .as_deref(),
        Some("host/docs")
    );
}

#[test]
fn missing_or_streaming_targets_do_not_leak_an_argument_envelope() {
    for input in [
        "",
        "{}",
        r#"{"url":"https://exa"#,
        r#"{"url":"  ","href":42}"#,
    ] {
        let entry = call("webfetch", input);
        let tool = Tool::from_entry(&entry, 0);
        assert!(tool.summary.is_empty() && tool.fetch.is_none());
        assert_eq!(running_step(&entry, ""), "Fetching a page");
    }
    let input = json!({"url":" ", "uri":" http://example.org/ "});
    assert_eq!(
        tool_detail("web_fetch", &input, None).as_deref(),
        Some("example.org")
    );
    assert_eq!(tool_detail("other", &input, None), None);
    assert_eq!(tool_label(&call("websearch", "")), "Search");
    assert_eq!(tool_label(&call("mcpToolCall", "")), "MCP");
}

#[test]
fn opencode_activity_follows_the_call_and_keeps_the_full_request_and_response() {
    let mut app = Workspace::default();
    let index = app.new_session(Scope {
        provider: Provider::OpenCode,
        project: "/repo".into(),
    });
    let url = "https://example.org/api/?key=private#section";
    let output = "## Timers\n\nUse `sleep`.";
    let input = json!({"url":url, "format":"markdown", "description":"Loading docs"});
    app.sessions[index].conversation.apply(
        Provider::OpenCode,
        "session.tool.input.started",
        &json!({"id":"a","name":"webfetch","_created":100}),
    );
    let pending = activity(&app.sessions[index], false).unwrap();
    assert_eq!(pending.label, "Fetching a page…");
    assert_eq!(pending.compact, Some("Fetching…"));

    app.sessions[index].conversation.apply(
        Provider::OpenCode,
        "session.tool.called",
        &json!({"id":"a","input":input}),
    );
    let session = &app.sessions[index];
    let live = activity(session, false).unwrap();
    assert_eq!(live.kind, ActivityKind::Tool);
    assert_eq!(live.label, "Fetching example.org/api…");
    assert_eq!(live.compact, Some("Fetching…"));
    assert_eq!(
        app.turn_preview(session).text.as_deref(),
        Some("Fetching example.org/api")
    );

    let c = &mut app.sessions[index].conversation;
    c.apply(
        Provider::OpenCode,
        "session.tool.success",
        &json!({"id":"a","output":output,"metadata":{"statusCode":200},"_created":500}),
    );
    let mut restored = Conversation::default();
    restored.history(
        Provider::OpenCode,
        &[json!({"id":"work","type":"assistant","content":[
            {"id":"a","type":"tool","tool":"webfetch","state":{"input":input,"content":null,"output":output,
                "metadata":{"statusCode":200},"status":"completed","time":{"start":100,"end":500}}}
        ]})],
        false,
    );
    for conversation in [c, &mut restored] {
        assert_eq!(conversation.entries.len(), 1);
        let tool = Tool::from_entry(&conversation.entries[0], 1000);
        assert_eq!(tool.outcome, Outcome::Success);
        assert_eq!(tool.timing, "0.4s");
        assert_eq!(tool.details, ["HTTP 200"]);
        assert_eq!(tool.output, output);
        let fetch = tool.fetch.unwrap();
        assert_eq!(fetch.url, url);
        assert!(fetch.markdown);
    }
}

#[test]
fn codex_open_page_prefers_the_url_and_survives_an_abbreviated_completion() {
    let mut c = Conversation::default();
    let url = "https://example.org/timer/";
    c.apply(Provider::Codex, "item/started", &json!({"item":{
        "type":"webSearch","id":"open","query":"Open timer docs","action":{"type":"openPage","url":url}
    }}));
    assert_eq!(
        running_step(c.foreground_entry().unwrap(), ""),
        "Fetching example.org/timer"
    );
    c.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{"type":"webSearch","id":"open"}}),
    );
    c.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{
            "type":"webFetch","id":"direct","url":url,"format":"markdown","output":"# Timer"
        }}),
    );
    c.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{
            "type":"dynamicToolCall","id":"custom","tool":"fetch_url","arguments":{"uri":url},
            "contentItems":[{"type":"inputText","text":"page"}]
        }}),
    );
    assert_eq!(c.entries.len(), 3);
    for entry in &c.entries {
        let tool = Tool::from_entry(entry, 0);
        assert_eq!(tool.name, "Fetch");
        assert_eq!(tool.summary, "example.org/timer");
        assert_eq!(tool.fetch.unwrap().url, url);
    }
    let direct = Tool::from_entry(&c.entries[1], 0);
    assert!(direct.fetch.unwrap().markdown);
    assert_eq!(direct.output, "# Timer");
    assert_eq!(c.entries[2].output, "page");
}

#[test]
fn failed_page_opens_keep_the_error_and_status_without_reclassifying_search_or_mcp() {
    let mut c = Conversation::default();
    let url = "https://example.org/missing/?q=secret";
    c.history(Provider::Codex, &[json!({"id":"turn","status":"completed","items":[
        {"id":"open","type":"webSearch","action":{"type":"open_page","url":url},
            "status":"failed","httpStatus":404,"error":"Page not found"},
        {"id":"search","type":"webSearch","action":{"type":"search","query":"timer"}},
        {"id":"mcp","type":"mcpToolCall","server":"docs","tool":"webfetch","arguments":{"url":url}}
    ]})], false);
    let page = Tool::from_entry(&c.entries[0], 0);
    assert_eq!(page.outcome, Outcome::Failure);
    assert_eq!(page.error, "Page not found");
    assert_eq!(page.details, ["HTTP 404"]);
    assert_eq!(page.summary, "example.org/missing");
    assert_eq!(page.fetch.unwrap().url, url);
    for (entry, name, target) in [
        (&c.entries[1], "Search", "timer"),
        (&c.entries[2], "MCP", "docs/webfetch"),
    ] {
        let tool = Tool::from_entry(entry, 0);
        assert_eq!(tool.name, name);
        assert_eq!(tool.summary, target);
        assert!(tool.fetch.is_none());
    }
}

#[test]
fn antigravity_url_reads_preserve_the_target_and_numbered_page_text_on_update() {
    for (name, kind) in [
        ("read_url_content", "read"),
        ("read_url", "search"),
        ("", "fetch"),
    ] {
        let mut c = Conversation::default();
        let url = "https://example.com/guide/";
        c.apply(Provider::Antigravity, "tool_call", &json!({
            "toolCallId":"a","name":name,"kind":kind,"rawInput":{"Url":url},"status":"in_progress"
        }));
        assert_eq!(
            running_step(c.foreground_entry().unwrap(), ""),
            "Fetching example.com/guide"
        );
        c.apply(
            Provider::Antigravity,
            "tool_call_update",
            &json!({
                "toolCallId":"a","status":"completed","rawOutput":"1: First\n2: Second"
            }),
        );
        assert_eq!(c.entries.len(), 1);
        let tool = Tool::from_entry(&c.entries[0], 0);
        assert_eq!(tool.name, "Fetch");
        assert_eq!(tool.fetch.unwrap().url, url);
        assert_eq!(tool.output, "1: First\n2: Second");
        assert!(tool.paths.is_empty());
    }
}
