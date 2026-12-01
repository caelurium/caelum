use super::*;
use crate::application::{Conversation, Snapshot};
use serde_json::{json, Value};

fn restored(snapshot: Value) -> Workspace {
    let snapshot: Snapshot = serde_json::from_value(snapshot).unwrap();
    let mut app = Workspace::default();
    app.enable_store("unused-report-test.json".into());
    let load = app.commands()[0].0;
    app.apply(Event::Completed(
        load,
        Ok(Reply::Snapshot(Some(Box::new(snapshot)))),
    ));
    app
}

fn message(id: &str, at: u64) -> Value {
    json!({"id": id, "type": "user", "text": id, "time": {"created": at}})
}

fn texts(chat: &Conversation) -> Vec<&str> {
    chat.entries
        .iter()
        .map(|entry| entry.text.as_str())
        .collect()
}

#[test]
fn reports_keep_their_place_through_live_messages_restart_refresh_and_older_pages() {
    let (mut app, _) = lead();
    app.start_swarm(0, "Review settings".into(), Setup::default())
        .unwrap();
    let before = message("before", 10);
    let between = message("between", 30);
    let after = message("after", crate::application::presentation::now() + 10_000);
    let session = &mut app.sessions[0];
    let run = Arc::make_mut(session.swarm.run.as_mut().unwrap());
    let chat = &mut session.conversation;
    chat.history(Provider::OpenCode, std::slice::from_ref(&before), false);
    run.finish_confirmation(Role::Explore, "brief".into(), chat);
    chat.history(Provider::OpenCode, std::slice::from_ref(&between), false);
    run.finish_confirmation(Role::Write, "review".into(), chat);
    run.finish_confirmation(Role::Write, "duplicate".into(), chat);
    chat.history(Provider::OpenCode, std::slice::from_ref(&after), false);
    let expected = ["before", "brief", "between", "review", "after"];
    assert_eq!(texts(chat), expected);
    assert!(!chat.working());
    let ids: Vec<_> = chat.entries.iter().map(|e| e.id.clone()).collect();

    let snapshot = serde_json::to_value(app.snapshot()).unwrap();
    let mut fresh = restored(snapshot);
    let chat = &mut fresh.sessions[0].conversation;
    assert_eq!(texts(chat), ["brief", "review"]);
    chat.history(Provider::OpenCode, std::slice::from_ref(&after), true);
    assert_eq!(texts(chat), ["brief", "review", "after"]);
    chat.history(Provider::OpenCode, &[before.clone(), between.clone()], true);
    assert_eq!(texts(chat), expected);
    chat.history(Provider::OpenCode, &[before, between, after], false);
    assert_eq!(texts(chat), expected);
    assert_eq!(
        chat.entries.iter().map(|e| &e.id).collect::<Vec<_>>(),
        ids.iter().collect::<Vec<_>>()
    );
}

#[test]
fn a_report_posted_to_an_empty_lead_stays_before_a_prompt_in_the_same_millisecond() {
    let (mut app, _) = lead();
    app.start_swarm(0, "Review settings".into(), Setup::default())
        .unwrap();
    let session = &mut app.sessions[0];
    let chat = &mut session.conversation;
    Arc::make_mut(session.swarm.run.as_mut().unwrap()).finish_confirmation(
        Role::Explore,
        "brief".into(),
        chat,
    );
    let at = chat.entries[0].started_at.unwrap();
    chat.history(Provider::OpenCode, &[message("follow-up", at)], false);
    assert_eq!(texts(chat), ["brief", "follow-up"]);
}

#[test]
fn older_runs_restore_plain_text_reports_using_the_recorded_stage_times_and_skip_empty_results() {
    let (mut app, _) = lead();
    app.start_swarm(0, "Review settings".into(), Setup::default())
        .unwrap();
    let mut snapshot = serde_json::to_value(app.snapshot()).unwrap();
    let saved = &mut snapshot["sessions"][0]["swarm"];
    saved["explorer_confirmation"] = json!("brief");
    saved["writer_confirmation"] = json!(" \n");
    saved["activity"] = json!([{"at": 20, "worker": null, "text": "Orchestrator confirmed explorer findings; starting writers"}]);
    let mut fresh = restored(snapshot);
    let chat = &mut fresh.sessions[0].conversation;
    chat.history(
        Provider::OpenCode,
        &[message("first", 10), message("last", 30)],
        true,
    );
    assert_eq!(texts(chat), ["first", "brief", "last"]);
}
