use super::*;

#[test]
fn history_reconciles_overlaps_lagging_deltas_and_unicode_for_both_providers() {
    for provider in [Provider::Codex, Provider::OpenCode] {
        let mut conversation = Conversation::default();
        let (method, delta, history, complete) = match provider {
            Provider::Codex => (
                "item/agentMessage/delta",
                json!({"itemId":"answer","delta":"café"}),
                vec![
                    json!({"status":"inProgress", "items":[{"id":"answer","type":"agentMessage","text":"Hello café ☁️"}]}),
                ],
                (
                    "item/completed",
                    json!({"item":{"id":"answer","type":"agentMessage","text":"Hello café ☁️ done"}}),
                ),
            ),
            Provider::OpenCode => (
                "session.text.delta",
                json!({"assistantMessageID":"answer","delta":"café"}),
                vec![
                    json!({"id":"answer","type":"assistant","content":[{"type":"text","text":"Hello café ☁️"}]}),
                ],
                (
                    "session.text.ended",
                    json!({"assistantMessageID":"answer","text":"Hello café ☁️ done"}),
                ),
            ),
            Provider::Antigravity => unreachable!(),
        };
        conversation.apply(provider, method, &delta);
        conversation.history(provider, &history, false);
        let mut next = delta.clone();
        next["delta"] = " ☁️ done".into();
        conversation.apply(provider, method, &next);
        assert_eq!(conversation.entries.len(), 1);
        assert_eq!(conversation.entries[0].text, "Hello café ☁️ done");
        conversation.apply(provider, complete.0, &complete.1);
        conversation.apply(provider, method, &delta);
        conversation.history(provider, &history, false);
        assert_eq!(
            conversation.entries[0].text, "Hello café ☁️ done",
            "late snapshots/deltas cannot truncate completed text"
        );
    }
}

#[test]
fn codex_turn_ids_stay_with_their_history_and_live_entries() {
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::Codex,
        &[json!({"id":"turn-7","status":"completed","items":[
            {"id":"prompt","type":"userMessage","content":[{"text":"Build"}]},
            {"id":"answer","type":"agentMessage","text":"Built"}
        ]})],
        false,
    );
    assert!(conversation
        .entries
        .iter()
        .all(|entry| entry.metadata["turnId"] == "turn-7"));

    conversation.apply(
        Provider::Codex,
        "turn/started",
        &json!({"turn":{"id":"turn-9"},"_created":1_000}),
    );
    conversation.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{"id":"live","type":"agentMessage","text":"Done"},"_created":2_000}),
    );
    let live = conversation
        .entries
        .iter()
        .find(|entry| entry.id == "codex-live")
        .unwrap();
    assert_eq!(live.metadata["turnId"], "turn-9");
}

#[test]
fn codex_legacy_history_renumbers_items_without_duplicating_the_turn() {
    let mut conversation = Conversation::default();
    conversation.apply(
        Provider::Codex,
        "turn/started",
        &json!({"turn":{"id":"turn-legacy"}}),
    );
    conversation.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{"id":"user-live","type":"userMessage","content":[{"type":"text","text":"Read note.txt from the remote checkout."}]}}),
    );
    for (id, command, output) in [
        ("call-one", "cat note.txt", "remote only"),
        ("call-two", "git status", "clean"),
    ] {
        conversation.apply(
            Provider::Codex,
            "item/completed",
            &json!({"item":{"id":id,"type":"commandExecution","command":command,"aggregatedOutput":output,"status":"completed"}}),
        );
    }
    conversation.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{"id":"msg_live","type":"agentMessage","text":"Confirmed in the VM checkout."}}),
    );
    conversation.history(
        Provider::Codex,
        &[json!({"id":"turn-legacy","status":"completed","items":[
            {"id":"item-1","type":"userMessage","content":[{"type":"text","text":"Read note.txt from the remote checkout."}]},
            {"id":"item-2","type":"commandExecution","command":"cat note.txt","aggregatedOutput":"remote only","status":"completed"},
            {"id":"item-3","type":"commandExecution","command":"git status","aggregatedOutput":"clean","status":"completed"},
            {"id":"item-4","type":"agentMessage","text":"Confirmed in the VM checkout."}
        ]})],
        false,
    );
    assert_eq!(
        conversation
            .entries
            .iter()
            .map(|entry| entry.id.as_str())
            .collect::<Vec<_>>(),
        [
            "codex-item-1",
            "codex-item-2",
            "codex-item-3",
            "codex-item-4"
        ]
    );
    assert_eq!(
        conversation
            .entries
            .iter()
            .map(|entry| entry.kind())
            .collect::<Vec<_>>(),
        [
            EntryKind::User,
            EntryKind::Tool,
            EntryKind::Tool,
            EntryKind::Assistant,
        ]
    );
    assert_eq!(conversation.entries[1].input, "cat note.txt");
    assert_eq!(conversation.entries[1].output, "remote only");
    assert_eq!(conversation.entries[2].input, "git status");
    assert_eq!(conversation.entries[2].output, "clean");
}

#[test]
fn codex_legacy_history_keeps_repeated_prompts_from_different_turns() {
    let mut conversation = Conversation::default();
    for (turn, reply) in [("turn-one", "First answer"), ("turn-two", "Second answer")] {
        conversation.apply(
            Provider::Codex,
            "turn/started",
            &json!({"turn":{"id":turn}}),
        );
        conversation.apply(
            Provider::Codex,
            "item/completed",
            &json!({"item":{"id":format!("{turn}-user"),"type":"userMessage","content":[{"type":"text","text":"Run the checks"}]}}),
        );
        conversation.apply(
            Provider::Codex,
            "item/completed",
            &json!({"item":{"id":format!("{turn}-reply"),"type":"agentMessage","text":reply}}),
        );
    }
    conversation.history(
        Provider::Codex,
        &[
            json!({"id":"turn-one","status":"completed","items":[
                {"id":"item-1","type":"userMessage","content":[{"type":"text","text":"Run the checks"}]},
                {"id":"item-2","type":"agentMessage","text":"First answer"}
            ]}),
            json!({"id":"turn-two","status":"completed","items":[
                {"id":"item-3","type":"userMessage","content":[{"type":"text","text":"Run the checks"}]},
                {"id":"item-4","type":"agentMessage","text":"Second answer"}
            ]}),
        ],
        false,
    );
    assert_eq!(
        conversation
            .entries
            .iter()
            .map(|entry| (entry.id.as_str(), entry.text.as_str()))
            .collect::<Vec<_>>(),
        [
            ("codex-item-1", "Run the checks"),
            ("codex-item-2", "First answer"),
            ("codex-item-3", "Run the checks"),
            ("codex-item-4", "Second answer"),
        ]
    );
}

#[test]
fn codex_keeps_distinct_items_with_similar_text_in_the_same_turn() {
    let mut conversation = Conversation::default();
    conversation.apply(
        Provider::Codex,
        "turn/started",
        &json!({"turn":{"id":"turn-one"}}),
    );
    conversation.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{"id":"msg-live","type":"agentMessage","text":"Done"}}),
    );
    conversation.history(
        Provider::Codex,
        &[json!({"id":"turn-one","status":"completed","items":[
            {"id":"msg-distinct","type":"agentMessage","text":"Done"},
            {"id":"item-3","type":"agentMessage","text":"Done with the next part."}
        ]})],
        false,
    );
    assert_eq!(conversation.entries.len(), 3);
    assert!(conversation
        .entries
        .iter()
        .any(|entry| entry.id == "codex-msg-live"));
}

#[test]
fn repeated_prompts_and_older_pages_do_not_duplicate_or_adopt_the_wrong_message() {
    let mut conversation = Conversation::default();
    conversation.optimistic("local-1".into(), "again".into());
    conversation.history(
        Provider::OpenCode,
        &[json!({"id":"old","type":"user","text":"again"})],
        true,
    );
    assert_eq!(conversation.entries.len(), 2);
    assert!(conversation.entries[1].optimistic());
    conversation.history(
        Provider::OpenCode,
        &[
            json!({"id":"old","type":"user","text":"again"}),
            json!({"id":"new","type":"user","text":"again"}),
        ],
        false,
    );
    assert_eq!(conversation.entries.len(), 2);
    assert!(conversation.entries.iter().all(|entry| !entry.optimistic()));
    conversation.history(
        Provider::OpenCode,
        &[json!({"id":"old","type":"user","text":"again"})],
        true,
    );
    assert_eq!(conversation.entries[1].id, "opencode-new");
}

#[test]
fn an_unmatched_image_prompt_cannot_block_reconciliation_of_later_turns() {
    for provider in [Provider::Codex, Provider::OpenCode] {
        let image = Attachment::image("screenshot.png".into(), b"\x89PNG\r\n\x1a\n").unwrap();
        let mut conversation = Conversation::default();
        conversation.optimistic(
            "local-image".into(),
            super::super::composer::with_context("Describe this", std::slice::from_ref(&image)),
        );
        for turn in 0..3 {
            conversation.optimistic(format!("local-{turn}"), "Follow up".into());
            let id = format!("user-{turn}");
            match provider {
                Provider::Codex => conversation.apply(provider, "item/started", &json!({
                    "item":{"id":id,"type":"userMessage","content":[{"type":"text","text":"Follow up"}]},
                })),
                Provider::OpenCode | Provider::Antigravity => conversation.history(provider, &[
                    json!({"id":id,"type":"user","text":"Follow up"}),
                ], false),
            }
            assert_eq!(
                conversation.entries.len(),
                turn + 2,
                "{provider:?} turn {turn}"
            );
            assert_eq!(
                conversation
                    .entries
                    .iter()
                    .filter(|e| e.optimistic())
                    .count(),
                1
            );
            assert_eq!(conversation.entries[0].id, "local-image");
        }
    }
}

#[test]
fn one_refresh_adopts_all_pending_prompts_once_without_consuming_a_later_repeat() {
    let mut conversation = Conversation::default();
    for id in ["local-first", "local-second"] {
        conversation.optimistic(id.into(), "again".into());
    }
    let history = [
        json!({"id":"first","type":"user","text":"again"}),
        json!({"id":"second","type":"user","text":"again"}),
    ];
    conversation.history(Provider::OpenCode, &history, false);
    assert_eq!(conversation.entries.len(), 2);
    assert!(conversation.entries.iter().all(|entry| !entry.optimistic()));
    conversation.optimistic("local-third".into(), "again".into());
    for _ in 0..2 {
        conversation.history(Provider::OpenCode, &history, false);
        assert_eq!(conversation.entries.len(), 3);
        assert!(
            conversation.entries[2].optimistic(),
            "an old echo is not the new submission"
        );
    }
    conversation.history(
        Provider::OpenCode,
        &[json!({"id":"third","type":"user","text":"again"})],
        false,
    );
    assert_eq!(conversation.entries.len(), 3);
    assert!(conversation.entries.iter().all(|entry| !entry.optimistic()));
}

#[test]
fn image_context_matching_preserves_older_messages_and_distinct_captures() {
    let image = Attachment::image("screenshot.png".into(), b"\x89PNG\r\n\x1a\n").unwrap();
    let other = Attachment::image("screenshot.png".into(), b"\x89PNG\r\n\x1a\nother").unwrap();
    let prompt =
        super::super::composer::with_context("Describe this", std::slice::from_ref(&image));
    let mut echo = image.clone();
    echo.id = "reconstructed-image".into();
    let echo = super::super::composer::with_context("Describe this", &[echo]);
    let old = json!({"id":"old","type":"user","text":echo});
    let mut conversation = Conversation::default();
    conversation.optimistic("local".into(), prompt);
    conversation.history(Provider::OpenCode, std::slice::from_ref(&old), true);
    conversation.history(Provider::OpenCode, &[old], false);
    assert_eq!(conversation.entries.len(), 2);
    assert!(conversation.entries[1].optimistic());

    conversation.history(Provider::OpenCode, &[json!({
        "id":"different","type":"user","text":super::super::composer::with_context("Describe this", &[other]),
    })], false);
    assert_eq!(conversation.entries.len(), 3);
    assert!(
        conversation.entries[1].optimistic(),
        "same filename is not the same captured image"
    );
    for _ in 0..2 {
        conversation.history(
            Provider::OpenCode,
            &[json!({
                "id":"new","type":"user","text":echo,
            })],
            false,
        );
        assert_eq!(conversation.entries.len(), 3);
        assert!(conversation.entries.iter().all(|entry| !entry.optimistic()));
        let entry = conversation
            .entries
            .iter()
            .find(|e| e.id == "opencode-new")
            .unwrap();
        let attachments = split_context(&entry.text).1;
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0].content, image.content);
    }
}

#[test]
fn antigravity_text_only_history_adopts_optimistic_image_prompts_in_order() {
    let first_image = Attachment::image("first.png".into(), b"\x89PNG\r\n\x1a\nfirst").unwrap();
    let second_image = Attachment::image("second.png".into(), b"\x89PNG\r\n\x1a\nsecond").unwrap();
    let first_prompt =
        super::super::composer::with_context("First fix", std::slice::from_ref(&first_image));
    let second_prompt =
        super::super::composer::with_context("Second fix", std::slice::from_ref(&second_image));

    let mut conversation = Conversation::default();
    conversation.optimistic("local-1".into(), first_prompt);
    conversation.history(
        Provider::Antigravity,
        &[
            json!({"id":"acp-user-1","type":"user","text":"First fix"}),
            json!({"id":"acp-assistant-1","type":"assistant","text":"Fixed first"}),
        ],
        false,
    );
    assert!(conversation.entries.iter().all(|e| !e.optimistic()));
    assert_eq!(conversation.entries.len(), 2);
    assert_eq!(
        split_context(&conversation.entries[0].text).1[0].content,
        first_image.content
    );

    conversation.optimistic("local-2".into(), second_prompt);
    conversation.history(
        Provider::Antigravity,
        &[
            json!({"id":"acp-user-1","type":"user","text":"First fix"}),
            json!({"id":"acp-assistant-1","type":"assistant","text":"Fixed first"}),
            json!({"id":"acp-user-2","type":"user","text":"Second fix"}),
            json!({"id":"acp-assistant-2","type":"assistant","text":"Fixed second"}),
        ],
        false,
    );
    assert!(conversation.entries.iter().all(|e| !e.optimistic()));
    assert_eq!(
        conversation
            .entries
            .iter()
            .map(|e| e.kind())
            .collect::<Vec<_>>(),
        vec![
            EntryKind::User,
            EntryKind::Assistant,
            EntryKind::User,
            EntryKind::Assistant,
        ]
    );
    assert_eq!(
        split_context(&conversation.entries[2].text).1[0].content,
        second_image.content
    );
}

#[test]
fn antigravity_merged_user_replay_adopts_all_optimistic_image_prompts_in_order() {
    let first_image = Attachment::image("first.png".into(), b"\x89PNG\r\n\x1a\nfirst").unwrap();
    let second_image = Attachment::image("second.png".into(), b"\x89PNG\r\n\x1a\nsecond").unwrap();
    let third_image = Attachment::image("third.png".into(), b"\x89PNG\r\n\x1a\nthird").unwrap();
    let first_prompt = super::super::composer::with_context(
        "Initial prompt with details",
        std::slice::from_ref(&first_image),
    );
    let second_prompt = super::super::composer::with_context(
        "here is an additional example",
        std::slice::from_ref(&second_image),
    );
    let third_prompt = super::super::composer::with_context(
        "Here is another example",
        std::slice::from_ref(&third_image),
    );

    let mut conversation = Conversation::default();
    conversation.optimistic("local-1".into(), first_prompt);
    conversation.optimistic("local-2".into(), second_prompt);
    conversation.optimistic("local-3".into(), third_prompt);
    conversation.history(
        Provider::Antigravity,
        &[
            json!({
                "id": "acp-user-1",
                "type": "user",
                "text": "Initial prompt with detailshere is an additional exampleHere is another example"
            }),
            json!({
                "id": "acp-assistant-2",
                "type": "assistant",
                "text": "Fixed all three cases."
            }),
        ],
        false,
    );

    assert!(conversation.entries.iter().all(|e| !e.optimistic()));
    assert_eq!(
        conversation
            .entries
            .iter()
            .map(|e| e.kind())
            .collect::<Vec<_>>(),
        vec![EntryKind::User, EntryKind::Assistant]
    );
    let attachments = split_context(&conversation.entries[0].text).1;
    assert_eq!(attachments.len(), 3);
    assert_eq!(attachments[0].content, first_image.content);
    assert_eq!(attachments[1].content, second_image.content);
    assert_eq!(attachments[2].content, third_image.content);
}

#[test]
fn antigravity_growing_user_replay_adopts_text_and_image_follow_ups() {
    let first = "Check the open PRs ";
    let second = "Sorry, I meant the ones for server reuse. ";
    let images = [
        Attachment::image("first.png".into(), b"\x89PNG\r\n\x1a\nfirst").unwrap(),
        Attachment::image("second.png".into(), b"\x89PNG\r\n\x1a\nsecond").unwrap(),
    ];
    for (a, b) in [(&[][..], &[][..]), (&images[..1], &images[1..])] {
        let mut conversation = Conversation::default();
        conversation.optimistic(
            "local-1".into(),
            super::super::composer::with_context(first, a),
        );
        conversation.history(
            Provider::Antigravity,
            &[json!({"id":"acp-user-1","type":"user","text":first})],
            false,
        );
        assert_eq!(conversation.entries.len(), 1);
        assert_eq!(conversation.entries[0].id, "acp-user-1");

        conversation.optimistic(
            "local-2".into(),
            super::super::composer::with_context(second, b),
        );
        let merged = format!("{first}{second}");
        let replay = [
            json!({"id":"acp-user-1","type":"user","text":merged}),
            json!({"id":"acp-assistant-2","type":"assistant","text":"Resolved"}),
        ];
        for _ in 0..2 {
            conversation.history(Provider::Antigravity, &replay, false);
            let [user, reply] = conversation.entries.as_slice() else {
                panic!("the follow-up should have joined the first prompt");
            };
            assert_eq!(user.id, "acp-user-1");
            assert_eq!(reply.id, "acp-assistant-2");
            let (text, attached) = split_context(&user.text);
            assert_eq!(text, merged);
            assert_eq!(attached, [a, b].concat());
        }
    }
}

#[test]
fn antigravity_refresh_recovers_a_stranded_prompt_after_later_turns() {
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::Antigravity,
        &[json!({"id":"acp-user-1","type":"user","text":"Check café"})],
        false,
    );
    conversation.optimistic("local-2".into(), "Also check the tests ".into());
    let replay = [
        json!({"id":"acp-user-1","type":"user","text":"Check caféAlso check the tests"}),
        json!({"id":"acp-assistant-2","type":"assistant","text":"Checked"}),
        json!({"id":"acp-user-3","type":"user","text":"Ship it"}),
        json!({"id":"acp-assistant-4","type":"assistant","text":"Shipped"}),
    ];
    // An initial load skips adoption, recreating the already-merged row
    // and the stranded local at the bottom of the transcript.
    conversation.history(Provider::Antigravity, &replay, true);
    assert_eq!(
        conversation.entries[0].text,
        "Check caféAlso check the tests"
    );
    assert_eq!(conversation.entries.last().unwrap().id, "local-2");

    conversation.history(Provider::Antigravity, &replay, false);
    assert_eq!(conversation.entries.len(), replay.len());
    assert!(conversation.entries.iter().all(|e| !e.optimistic()));
    assert_eq!(conversation.entries.last().unwrap().id, "acp-assistant-4");
}

#[test]
fn antigravity_trimmed_replay_adopts_a_text_only_prompt() {
    let mut conversation = Conversation::default();
    conversation.optimistic("local-1".into(), "  Run the tests \n".into());
    conversation.history(
        Provider::Antigravity,
        &[json!({"id":"acp-user-1","type":"user","text":"Run the tests"})],
        false,
    );
    assert_eq!(conversation.entries.len(), 1);
    assert_eq!(conversation.entries[0].id, "acp-user-1");
    assert_eq!(conversation.entries[0].text, "Run the tests");
}

#[test]
fn antigravity_recovers_an_untracked_local_but_keeps_a_fresh_repeat() {
    let mut conversation = Conversation::default();
    conversation.optimistic("local-stranded".into(), "do it".into());
    let replay = [
        json!({"id":"acp-user-1","type":"user","text":"Check first.Then do it"}),
        json!({"id":"acp-assistant-2","type":"assistant","text":"Done"}),
        json!({"id":"acp-user-3","type":"user","text":"Ship it"}),
        json!({"id":"acp-assistant-4","type":"assistant","text":"Shipped"}),
    ];
    conversation.history(Provider::Antigravity, &replay, true);
    assert_eq!(conversation.entries.last().unwrap().id, "local-stranded");
    conversation.optimistic("local-repeat".into(), "do it".into());
    conversation.history(Provider::Antigravity, &replay, false);
    assert_eq!(conversation.entries.len(), replay.len() + 1);
    assert_eq!(conversation.entries.last().unwrap().id, "local-repeat");
}

#[test]
fn antigravity_old_replay_cannot_claim_a_fresh_repeat_even_inside_a_merged_prompt() {
    for previous in ["do it", "do it \n", "please do it", "do it twice"] {
        let mut conversation = Conversation::default();
        let mut replay = vec![
            json!({"id":"acp-user-1","type":"user","text":previous}),
            json!({"id":"acp-assistant-2","type":"assistant","text":"Done"}),
        ];
        conversation.history(Provider::Antigravity, &replay, false);
        conversation.optimistic("local-repeat".into(), "do it".into());
        for _ in 0..2 {
            conversation.history(Provider::Antigravity, &replay, false);
            assert_eq!(conversation.entries.len(), 3, "{previous}");
            assert_eq!(conversation.entries[2].id, "local-repeat");
            assert!(conversation.entries[2].optimistic());
        }
        replay.push(json!({"id":"acp-user-3","type":"user","text":"do it"}));
        conversation.history(Provider::Antigravity, &replay, false);
        assert_eq!(conversation.entries.len(), 3);
        assert_eq!(conversation.entries[2].id, "acp-user-3");
    }
}

#[test]
fn antigravity_partial_replay_confirms_the_first_of_two_identical_sends() {
    let mut conversation = Conversation::default();
    let replay = |text: &str| [json!({"id":"acp-user-1","type":"user","text":text})];
    conversation.history(Provider::Antigravity, &replay("Check first."), false);
    conversation.optimistic("local-first".into(), "do it".into());
    conversation.optimistic("local-repeat".into(), "do it".into());
    for _ in 0..2 {
        conversation.history(Provider::Antigravity, &replay("Check first.do it"), false);
        assert_eq!(conversation.entries.len(), 2);
        assert_eq!(conversation.entries[1].id, "local-repeat");
    }
    conversation.history(
        Provider::Antigravity,
        &replay("Check first.do itdo it"),
        false,
    );
    assert_eq!(conversation.entries.len(), 1);
    assert_eq!(conversation.entries[0].text, "Check first.do itdo it");
}

#[test]
fn antigravity_only_new_bytes_of_a_growing_replay_can_claim_pending_prompts() {
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::Antigravity,
        &[json!({"id":"acp-user-1","type":"user","text":"do it"})],
        false,
    );
    conversation.optimistic("local-repeat".into(), "do it".into());
    conversation.optimistic("local-next".into(), "then ship".into());
    conversation.history(
        Provider::Antigravity,
        &[json!({"id":"acp-user-1","type":"user","text":"do itthen ship"})],
        false,
    );
    assert_eq!(conversation.entries.len(), 2);
    assert_eq!(conversation.entries[1].id, "local-repeat");
}

#[test]
fn delayed_history_preserves_live_tool_output_snapshots() {
    let mut conversation = Conversation::default();
    let history = vec![json!({"id":"message","type":"assistant","content":[{
        "id":"tool", "type":"tool", "name":"bash", "state":{"status":"running","input":{"command":"test"},"content":[{"type":"text","text":"prefix"}]}
    }]})];
    conversation.history(Provider::OpenCode, &history, false);
    conversation.apply(
        Provider::OpenCode,
        "session.tool.updated",
        &json!({"id":"tool","output":"prefix and live output"}),
    );
    conversation.history(Provider::OpenCode, &history, false);
    assert_eq!(conversation.entries.len(), 1);
    assert_eq!(conversation.entries[0].output, "prefix and live output");
}

#[test]
fn delayed_history_cannot_overwrite_live_activity_or_another_session() {
    let mut workspace = Workspace::default();
    let first = started(&mut workspace, scope(Provider::Codex, "/a"), "one");
    workspace.refresh(first);
    let (resume, _) = workspace.commands().pop().unwrap();
    workspace.apply(Event::Completed(
        resume,
        Ok(Reply::Session(summary(scope(Provider::Codex, "/a"), "one"))),
    ));
    let (history, _) = workspace.commands().pop().unwrap();
    let second = workspace.new_session(scope(Provider::Codex, "/a"));
    workspace.apply(codex(
        "/a",
        "one",
        "item/agentMessage/delta",
        json!({"itemId":"answer","delta":"live"}),
    ));
    workspace.apply(Event::Completed(history, Ok(page(vec![json!({"status":"inProgress","items":[{"id":"answer","type":"agentMessage","text":"li"}]})], false))));
    assert!(workspace.sessions[first].working());
    assert_eq!(
        workspace.sessions[first]
            .conversation
            .entries
            .last()
            .unwrap()
            .text,
        "live"
    );
    assert_eq!(workspace.selected, Some(second));
    assert!(workspace.sessions[second].conversation.entries.is_empty());
}

#[test]
fn history_started_before_cancellation_cannot_resurrect_work() {
    let mut workspace = Workspace::default();
    let index = started(&mut workspace, scope(Provider::Codex, "/a"), "one");
    workspace.refresh(index);
    let resume = workspace.commands().pop().unwrap().0;
    workspace.apply(Event::Completed(
        resume,
        Ok(Reply::Session(Summary {
            working: true,
            ..summary(scope(Provider::Codex, "/a"), "one")
        })),
    ));
    let history = workspace.commands().pop().unwrap().0;
    workspace.cancel(index);
    let cancel = workspace.commands().pop().unwrap().0;
    workspace.apply(Event::Completed(cancel, Ok(Reply::Done)));
    workspace.apply(Event::Completed(history, Ok(page(Vec::new(), true))));
    assert!(!workspace.sessions[index].working());
    assert!(!workspace.sessions[index].stopping());
}

#[test]
fn initial_history_precedes_nonoverlapping_live_output_and_refresh_keeps_pagination() {
    let mut workspace = Workspace::default();
    let index = workspace.new_session(scope(Provider::Codex, "/a"));
    workspace.sessions[index].remote_id = Some("one".into());
    workspace.sessions[index].invalidate_history();
    workspace.refresh(index);
    let resume = workspace.commands().pop().unwrap().0;
    workspace.apply(Event::Completed(
        resume,
        Ok(Reply::Session(summary(scope(Provider::Codex, "/a"), "one"))),
    ));
    let history = workspace.commands().pop().unwrap().0;
    workspace.apply(codex(
        "/a",
        "one",
        "item/agentMessage/delta",
        json!({"itemId":"new", "delta":"New response"}),
    ));
    workspace.apply(Event::Completed(history, Ok(Reply::History(SessionHistoryPage {
        data: vec![json!({"status":"completed","items":[{"id":"old","type":"agentMessage","text":"Older response"}]})],
        next_cursor: Some("older".into()), is_working: Some(false), model: None, effort: None, agent: None,
    }))));
    assert_eq!(
        workspace.sessions[index].conversation.entries[0].id,
        "codex-old"
    );
    assert_eq!(
        workspace.sessions[index].conversation.entries[1].id,
        "codex-new"
    );
    assert!(workspace.sessions[index].working());
    workspace.older(index);
    let older = workspace.commands().pop().unwrap().0;
    workspace.apply(Event::Completed(older, Ok(page(Vec::new(), false))));
    workspace.refresh(index);
    let resume = workspace.commands().pop().unwrap().0;
    workspace.apply(Event::Completed(
        resume,
        Ok(Reply::Session(summary(scope(Provider::Codex, "/a"), "one"))),
    ));
    let refresh = workspace.commands().pop().unwrap().0;
    workspace.apply(Event::Completed(
        refresh,
        Ok(Reply::History(SessionHistoryPage {
            data: Vec::new(),
            next_cursor: Some("older".into()),
            is_working: None,
            model: None,
            effort: None,
            agent: None,
        })),
    ));
    assert!(
        workspace.sessions[index].next_cursor().is_none(),
        "refresh must not reset the already-exhausted older cursor"
    );
}

#[test]
fn antigravity_refresh_drops_stale_replayed_entries_instead_of_moving_them_after_new_messages() {
    let mut conversation = Conversation::default();
    conversation.history(
        Provider::Antigravity,
        &[
            json!({"id": "acp-user-1", "type": "user", "text": "Initial prompt"}),
            json!({"id": "acp-reasoning-2", "type": "reasoning", "text": "Old thought"}),
            json!({"id": "acp-assistant-3", "type": "assistant", "text": "Old response"}),
        ],
        true,
    );
    conversation.apply(
        Provider::Antigravity,
        "plan",
        &json!({"entries": [{"content": "Ship fixes", "status": "completed"}]}),
    );

    conversation.optimistic("local-1".into(), "Follow up".into());
    conversation.apply(
        Provider::Antigravity,
        "agent_message_chunk",
        &json!({"content": {"type": "text", "text": "New reply"}}),
    );
    conversation.apply(
        Provider::Antigravity,
        "antigravity/turnCompleted",
        &json!({"stopReason": "end_turn"}),
    );

    // Subsequent full session/load where earlier synthetic counters shifted and `acp-plan`
    // is absent from replay: stale `acp-*` entries must not be pushed after the new turn.
    conversation.history(
        Provider::Antigravity,
        &[
            json!({"id": "acp-user-1", "type": "user", "text": "Initial prompt"}),
            json!({"id": "acp-assistant-2", "type": "assistant", "text": "Old response"}),
            json!({"id": "acp-user-3", "type": "user", "text": "Follow up"}),
            json!({"id": "acp-assistant-4", "type": "assistant", "text": "New reply"}),
        ],
        false,
    );

    let summary: Vec<(&str, &str)> = conversation
        .entries
        .iter()
        .map(|entry| (entry.id.as_str(), entry.text.as_str()))
        .collect();
    assert_eq!(
        summary,
        vec![
            ("acp-user-1", "Initial prompt"),
            ("acp-assistant-2", "Old response"),
            ("acp-user-3", "Follow up"),
            ("acp-assistant-4", "New reply"),
        ]
    );
}

#[test]
fn antigravity_live_tool_call_after_yield_does_not_drop_settled_live_assistant() {
    let mut conversation = Conversation::default();
    conversation.apply(
        Provider::Antigravity,
        "agent_message_chunk",
        &json!({"content": {"type": "text", "text": "Running checks in background"}}),
    );
    conversation.apply(Provider::Antigravity, "antigravity/turnYielded", &json!({}));
    conversation.apply(
        Provider::Antigravity,
        "tool_call",
        &json!({
            "toolCallId": "call-1",
            "name": "run_command",
            "status": "in_progress",
            "args": {"CommandLine": "make check"}
        }),
    );

    assert_eq!(conversation.entries.len(), 2);
    assert_eq!(conversation.entries[0].kind(), EntryKind::Assistant);
    assert_eq!(conversation.entries[0].text, "Running checks in background");
    assert_eq!(conversation.entries[1].id, "acp-tool-call-1");
}

#[test]
fn codex_refresh_keeps_unmatched_replies_with_their_turns() {
    let mut conversation = Conversation::default();
    let mut history = Vec::new();
    for turn in ["first", "second", "latest"] {
        history.push(json!({"id":turn,"status":"completed","items":[
            {"id":format!("{turn}-prompt"),"type":"userMessage","content":[{"text":turn}]}
        ]}));
        conversation.history(Provider::Codex, &history, false);
        conversation.apply(
            Provider::Codex,
            "item/completed",
            &json!({"turnId":turn,"item":{"id":format!("{turn}-answer"),"type":"agentMessage","text":format!("{turn} reply")}}),
        );
    }
    history[2]["items"].as_array_mut().unwrap().push(json!({
        "id":"latest-answer","type":"agentMessage","text":"latest reply"
    }));
    for _ in 0..2 {
        conversation.history(Provider::Codex, &history, false);
        assert_eq!(
            conversation
                .entries
                .iter()
                .map(|e| e.text.as_str())
                .collect::<Vec<_>>(),
            [
                "first",
                "first reply",
                "second",
                "second reply",
                "latest",
                "latest reply"
            ]
        );
    }
}

#[test]
fn codex_delta_without_start_reconciles_with_numbered_history() {
    let mut conversation = Conversation::default();
    conversation.apply(
        Provider::Codex,
        "item/agentMessage/delta",
        &json!({"turnId":"old","itemId":"msg","delta":"Old reply"}),
    );
    conversation.apply(
        Provider::Codex,
        "turn/completed",
        &json!({"turn":{"id":"old"}}),
    );
    conversation.history(
        Provider::Codex,
        &[
            json!({"id":"old","items":[{"id":"item-1","type":"agentMessage","text":"Old reply"}]}),
            json!({"id":"new","items":[{"id":"item-2","type":"agentMessage","text":"New reply"}]}),
        ],
        false,
    );
    assert_eq!(conversation.entries.len(), 2);
    assert_eq!(conversation.entries[0].id, "codex-item-1");
    assert_eq!(conversation.entries[1].text, "New reply");
}

#[test]
fn codex_refresh_during_stream_does_not_leave_a_second_answer() {
    let mut conversation = Conversation::default();
    conversation.apply(
        Provider::Codex,
        "turn/started",
        &json!({"turn":{"id":"one"}}),
    );
    conversation.apply(
        Provider::Codex,
        "item/agentMessage/delta",
        &json!({"itemId":"live","delta":"In"}),
    );
    conversation.history(
        Provider::Codex,
        &[json!({"id":"one","status":"inProgress","items":[
            {"id":"item-1","type":"agentMessage","text":"In"}
        ]})],
        false,
    );
    conversation.apply(
        Provider::Codex,
        "item/completed",
        &json!({"item":{"id":"live","type":"agentMessage","text":"In sync"}}),
    );
    conversation.history(
        Provider::Codex,
        &[
            json!({"id":"one","items":[{"id":"item-1","type":"agentMessage","text":"In sync"}]}),
            json!({"id":"two","items":[{"id":"item-2","type":"agentMessage","text":"In sync"}]}),
        ],
        false,
    );
    assert_eq!(conversation.entries.len(), 2);
    assert_eq!(conversation.entries[0].metadata["turnId"], "one");
    assert_eq!(conversation.entries[1].metadata["turnId"], "two");
}
