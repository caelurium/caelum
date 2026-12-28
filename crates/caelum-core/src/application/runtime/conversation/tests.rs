use super::*;
use crate::application::{Command, Event, Scope, Workspace};
use serde_json::Value;

#[test]
fn first_image_send_keeps_its_id_through_session_creation_and_the_prompt_request() {
    let dir = tempfile::tempdir().unwrap();
    let service = crate::opencode::ServiceHome::managed(dir.path());
    let mut providers = ProviderRuntime::default();
    providers.opencode =
        service.with_brokers(providers.approvals.clone(), providers.questions.clone());
    let mut app = Workspace::default();
    let index = app.new_session(Scope {
        project: dir.path().to_string_lossy().into_owned(),
        provider: Provider::OpenCode,
    });
    app.commands();
    let image = Attachment::image("Pasted image.png".into(), b"\x89PNG\r\n\x1a\n").unwrap();
    app.sessions[index].attachments.push(image.clone());
    assert!(app.send(index, "Describe".into()));
    let pending = app.sessions[index].conversation.entries[0].id.clone();
    let (start, mut command) = app.commands().pop().unwrap();
    app.apply(Event::Completed(start, providers.execute(&mut command)));
    let (send, command) = app.commands().pop().unwrap();
    let mut command: Command =
        serde_json::from_value(serde_json::to_value(command).unwrap()).unwrap();
    let reply = providers.execute(&mut command).unwrap();
    app.apply(Event::Completed(send, Ok(reply)));
    providers.shutdown();

    let request: Value =
        serde_json::from_slice(&std::fs::read(dir.path().join("prompt-request.json")).unwrap())
            .unwrap();
    let id = request["id"].as_str().unwrap();
    assert!(id.starts_with("msg_"));
    assert_eq!(pending, format!("opencode-{id}"));
    assert_eq!(request["files"].as_array().unwrap().len(), 1);
    assert_eq!(request["files"][0]["uri"], image.content);
}
