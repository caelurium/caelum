use super::*;
use caelum_protocol::{ApprovalDecision, ApprovalPrompt, ApprovalRule};

fn pending(owner: &SessionKey, token: &str, rule: &ApprovalRule) -> ApprovalPrompt {
    ApprovalPrompt {
        attempt: token.into(),
        repeatable: Some(rule.clone()),
        supports_allow_always: false,
        provider: owner.scope.provider.as_str().into(),
        project_path: owner.scope.project.clone(),
        session_id: Some(owner.id.clone()),
        request_id: "reused".into(),
        summary: "Request".into(),
        description: String::new(),
    }
}
fn decisions(app: &mut Workspace) -> Vec<(u64, ApprovalPrompt, ApprovalDecision)> {
    app.commands()
        .into_iter()
        .filter_map(|(r, c)| match c {
            Command::Approve(p, d) => Some((r, p, d)),
            _ => None,
        })
        .collect()
}

fn one_shot(owner: &SessionKey, token: &str) -> ApprovalPrompt {
    ApprovalPrompt {
        attempt: token.into(),
        repeatable: None,
        supports_allow_always: false,
        provider: owner.scope.provider.as_str().into(),
        project_path: owner.scope.project.clone(),
        session_id: Some(owner.id.clone()),
        request_id: format!("request-{token}"),
        summary: "Run the checks".into(),
        description: "Command: cargo test --workspace".into(),
    }
}

#[test]
fn grants_are_session_scoped_one_shot_audited_and_revocable() {
    let mut app = Workspace::default();
    let keys = [
        (Provider::Codex, "boat://checkout/first", "one"),
        (Provider::Codex, "boat://checkout/second", "one"),
        (Provider::Codex, "boat://checkout/first", "two"),
        (Provider::OpenCode, "/local", "one"),
        (Provider::Codex, "/local", "one"),
    ]
    .map(|(p, path, id)| {
        let i = app.new_session(scope(p, path));
        app.sessions[i].remote_id = Some(id.into());
        app.sessions[i].key().unwrap()
    });
    let owner = &keys[0];
    let rule = ApprovalRule::ExactCommand("git status".into());
    let first = pending(owner, "1", &rule);
    app.apply(Event::Approvals(vec![first.clone()]));
    app.allow_similar(first.clone());
    let [(r, _, ApprovalDecision::AllowOnce)] = decisions(&mut app)[..] else {
        panic!("expected one-shot grant")
    };
    assert!(app.approval_rules(owner).is_empty());
    app.apply(Event::Completed(r, Ok(Reply::Done)));
    assert_eq!(app.approval_rules(owner), std::slice::from_ref(&rule));
    assert!(decisions(&mut app).is_empty());
    let second = pending(owner, "2", &rule);
    let mut all = vec![second.clone()];
    all.extend(
        keys[1..]
            .iter()
            .enumerate()
            .map(|(i, k)| pending(k, &format!("other-{i}"), &rule)),
    );
    let mut altered = pending(owner, "unrelated", &ApprovalRule::ExactCommand("ls".into()));
    altered.request_id = "different".into();
    all.push(altered.clone());
    app.apply(Event::Approvals(all.clone()));
    let auto = decisions(&mut app);
    assert_eq!(auto.len(), 1);
    assert_eq!(
        (&auto[0].1, auto[0].2),
        (&second, ApprovalDecision::AllowOnce)
    );
    app.apply(Event::Approvals(all));
    assert!(decisions(&mut app).is_empty());
    app.apply(Event::Completed(auto[0].0, Ok(Reply::Done)));
    assert_eq!(
        app.sessions[0].conversation.entries.last().unwrap().text,
        rule.to_string()
    );
    assert!(app.sessions[1..]
        .iter()
        .all(|s| s.conversation.entries.is_empty()));

    app.allow_similar(altered.clone());
    let (r, _, _) = decisions(&mut app).pop().unwrap();
    app.apply(Event::Completed(r, Ok(Reply::Done)));
    assert_eq!(app.approval_rules(owner).len(), 2);
    app.revoke_approval_rules(owner, Some(&rule));
    assert_eq!(app.approval_rules(owner), [altered.repeatable.unwrap()]);
    app.apply(Event::Approvals(vec![pending(owner, "3", &rule)]));
    assert!(decisions(&mut app).is_empty());
    assert!(!serde_json::to_string(&app.snapshot())
        .unwrap()
        .contains("ExactCommand"));
    app.revoke_approval_rules(owner, None);
    assert!(app.approval_rules(owner).is_empty());
}

#[test]
fn provider_always_is_explicit_and_does_not_grant_a_session_rule() {
    let mut app = Workspace::default();
    let slot = started(&mut app, scope(Provider::Antigravity, "/a"), "one");
    let owner = app.sessions[slot].key().unwrap();
    let mut prompt = pending(&owner, "first", &ApprovalRule::ReadFile("README.md".into()));
    app.apply(Event::Approvals(vec![prompt.clone()]));
    assert!(!app.respond_to_approval(slot, prompt.clone(), ApprovalDecision::AllowAlways));
    assert!(decisions(&mut app).is_empty());
    prompt.supports_allow_always = true;
    app.apply(Event::Approvals(vec![prompt.clone()]));
    assert!(app.respond_to_approval(slot, prompt.clone(), ApprovalDecision::AllowAlways));
    assert!(!app.respond_to_approval(slot, prompt.clone(), ApprovalDecision::AllowOnce));
    let issued = decisions(&mut app);
    assert_eq!(issued.len(), 1);
    assert_eq!(issued[0].2, ApprovalDecision::AllowAlways);
    app.apply(Event::Completed(issued[0].0, Ok(Reply::Done)));
    assert!(app.approval_rules(&owner).is_empty());
    prompt.attempt = "next".into();
    app.apply(Event::Approvals(vec![prompt.clone()]));
    assert!(decisions(&mut app).is_empty());
    app.allow_similar(prompt);
    assert_eq!(decisions(&mut app)[0].2, ApprovalDecision::AllowOnce);
}

#[test]
fn overview_approval_answers_require_the_current_ready_owner_and_are_one_shot() {
    let mut app = Workspace::default();
    let first = started(&mut app, scope(Provider::Codex, "/a"), "one");
    let second = started(&mut app, scope(Provider::Codex, "/b"), "two");
    let owner = app.sessions[first].key().unwrap();
    let prompt = one_shot(&owner, "first");
    app.apply(Event::Approvals(vec![prompt.clone()]));
    app.commands();

    assert!(
        !app.respond_to_approval(second, prompt.clone(), ApprovalDecision::AllowOnce),
        "a request must not be answered from another session"
    );
    let mut stale = prompt.clone();
    stale.request_id = "expired".into();
    assert!(
        !app.respond_to_approval(first, stale, ApprovalDecision::AllowOnce),
        "a stale request must not be answered"
    );
    assert!(decisions(&mut app).is_empty());

    assert!(app.respond_to_approval(first, prompt.clone(), ApprovalDecision::AllowOnce));
    let issued = decisions(&mut app);
    assert_eq!(issued.len(), 1);
    assert!(
        !app.respond_to_approval(first, prompt.clone(), ApprovalDecision::AllowOnce),
        "a repeated click must not send a second one-shot decision"
    );
    assert!(decisions(&mut app).is_empty());

    app.apply(Event::Completed(issued[0].0, Err("offline".into())));
    assert!(app.respond_to_approval(first, prompt, ApprovalDecision::Deny));
    assert_eq!(decisions(&mut app).len(), 1);

    app.apply(Event::Approvals(vec![]));
    let next = one_shot(&owner, "second");
    app.apply(Event::Approvals(vec![next.clone()]));
    app.commands();
    app.sessions[first].disconnected = true;
    assert!(
        !app.respond_to_approval(first, next, ApprovalDecision::Deny),
        "a disconnected provider must not receive a decision"
    );
    assert!(decisions(&mut app).is_empty());
}

#[test]
fn two_pending_approvals_for_one_session_answer_the_exact_request() {
    let mut app = Workspace::default();
    let index = started(&mut app, scope(Provider::Codex, "/a"), "one");
    let owner = app.sessions[index].key().unwrap();
    let first = one_shot(&owner, "first");
    let second = one_shot(&owner, "second");
    app.apply(Event::Approvals(vec![first.clone(), second.clone()]));
    app.commands();

    assert!(app.respond_to_approval(index, first.clone(), ApprovalDecision::AllowOnce));
    let issued = decisions(&mut app);
    assert_eq!(issued.len(), 1);
    assert_eq!(issued[0].1.request_id, first.request_id);
    assert!(
        !app.respond_to_approval(index, first.clone(), ApprovalDecision::AllowOnce),
        "the exact request is one-shot"
    );

    assert!(
        app.respond_to_approval(index, second, ApprovalDecision::Deny),
        "a second request from the same session is still answerable"
    );
    assert_eq!(decisions(&mut app).len(), 1);
}

#[test]
fn project_wide_approvals_answer_only_from_an_active_session() {
    let mut app = Workspace::default();
    let first = started(&mut app, scope(Provider::Codex, "/a"), "one");
    let second = started(&mut app, scope(Provider::Codex, "/a"), "two");
    app.sessions[first].conversation.set_working(false);
    app.sessions[second].conversation.set_working(false);
    let owner = app.sessions[first].key().unwrap();
    let mut prompt = one_shot(&owner, "project");
    prompt.session_id = None;
    app.apply(Event::Approvals(vec![prompt.clone()]));
    app.commands();

    assert!(
        !app.respond_to_approval(first, prompt.clone(), ApprovalDecision::AllowOnce),
        "an idle session must not answer a project-wide request"
    );
    app.sessions[first].conversation.set_working(true);
    assert!(!app.respond_to_approval(second, prompt.clone(), ApprovalDecision::AllowOnce));
    assert!(app.respond_to_approval(first, prompt, ApprovalDecision::AllowOnce));
    assert_eq!(decisions(&mut app).len(), 1);
}

#[test]
fn failed_grants_revocation_and_manual_decisions_win_over_late_replies() {
    let mut app = Workspace::default();
    let slot = app.new_session(scope(Provider::OpenCode, "/a"));
    app.sessions[slot].remote_id = Some("session".into());
    let owner = app.sessions[slot].key().unwrap();
    let rule = ApprovalRule::ReadFile("README.md".into());
    for success in [false, true] {
        let p = pending(&owner, "original", &rule);
        app.apply(Event::Approvals(vec![p.clone()]));
        app.allow_similar(p);
        let (r, _, _) = decisions(&mut app).pop().unwrap();
        app.revoke_approval_rules(&owner, None);
        app.apply(Event::Completed(
            r,
            if success {
                Ok(Reply::Done)
            } else {
                Err("expired".into())
            },
        ));
        assert!(app.approval_rules(&owner).is_empty());
    }
    let grant = pending(&owner, "grant", &rule);
    let mut deny = pending(&owner, "deny", &rule);
    deny.request_id = "second".into();
    app.apply(Event::Approvals(vec![grant.clone(), deny.clone()]));
    app.allow_similar(grant);
    app.approve(deny, ApprovalDecision::Deny);
    let replies = decisions(&mut app);
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[1].2, ApprovalDecision::Deny);
    app.apply(Event::Completed(replies[0].0, Ok(Reply::Done)));
    assert!(decisions(&mut app).is_empty());
}
