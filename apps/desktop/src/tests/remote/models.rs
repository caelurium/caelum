mod effort;

use super::*;
use crate::live::{live, live_mut};
use caelum_core::remote::{ModelCatalogue, ModelLists};
use caelum_protocol::{ProviderChoice, ProviderModelChoice};

const VM: &str = "checkout-example";
const DRAFT: &str = "First message, still unsent.";

fn catalogue() -> ModelLists {
    let model = |id: &str, name: &str| ProviderModelChoice {
        id: id.into(),
        name: name.into(),
        provider: None,
        context_window: None,
        efforts: vec![],
        default_effort: None,
    };
    let mut open = vec![model("route:a", "Example quick")];
    open.extend((0..70).map(|i| model(&format!("other:{i}"), "Other model")));
    open.push(model("route:b", "Example detailed"));
    [
        (VmProvider::Pi, open.into()),
        (
            VmProvider::Codex,
            [
                ProviderModelChoice {
                    efforts: ["none", "low", "high", "xhigh"]
                        .map(|id| ProviderChoice {
                            id: id.into(),
                            name: id.into(),
                        })
                        .into(),
                    default_effort: Some("low".into()),
                    ..model("codex-only", "Example Codex")
                },
                model("codex-basic", "Basic model"),
            ]
            .into(),
        ),
    ]
    .into()
}

fn fresh() -> Runtime<Workspace> {
    let mut rt = design_runtime("", (800., 620.));
    rt.update(|s, _| crate::remote::scene(s, "remote-machine"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    click(&mut rt, "vm-threads");
    click(&mut rt, "new-vm-session");
    let key = live(&rt.state).app.remote.saved.checkouts[VM]
        .thread
        .editor_key(VM);
    let field = format!("remote-draft-{key}");
    fill(&mut rt, &field, DRAFT);
    assert!(
        live_mut(&mut rt.state)
            .app
            .commands()
            .iter()
            .all(|(_, c)| !matches!(c, Command::Remote(_)))
    );
    rt
}

fn requested(rt: &mut Runtime<Workspace>) -> u64 {
    let cmds = live_mut(&mut rt.state).app.commands();
    let [(r, Command::Remote(Operation::Models))] = cmds.as_slice() else {
        panic!("{cmds:?}")
    };
    *r
}

fn complete(rt: &mut Runtime<Workspace>, r: u64, result: Result<Outcome, String>) {
    rt.update(|s, _| live_mut(s).apply(Event::Completed(r, result.map(Reply::Remote))));
    advance(rt, 0.2);
}

#[test]
fn stop_during_vm_submission_waits_for_the_confirmed_conversation() {
    let mut rt = fresh();
    click(&mut rt, "remote-send");
    let (req, Command::Remote(Operation::Prompt(_, prompt))) =
        live_mut(&mut rt.state).app.commands().pop().unwrap()
    else {
        panic!()
    };
    click(&mut rt, "remote-stop");
    assert!(!element(&rt, "remote-stop").focusable);
    assert!(live_mut(&mut rt.state).app.commands().is_empty());
    let run = caelum_core::remote::Run {
        provider: prompt.provider,
        conversation: "new-chat".into(),
        id: "run".into(),
        prompt: "prompt".into(),
    };
    complete(&mut rt, req, Ok(Outcome::Accepted(run.clone())));
    let commands = live_mut(&mut rt.state).app.commands();
    assert!(matches!(
        commands.as_slice(),
        [
            (_, Command::Remote(Operation::Interrupt(_, stopped))),
            (_, Command::Remote(Operation::Follow(_, followed, _)))
        ] if stopped == &run && followed == &run
    ));
    complete(&mut rt, commands[0].0, Err("Stop failed".into()));
    assert!(element(&rt, "remote-stop").focusable);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Stop failed"))
    );
    click(&mut rt, "remote-stop");
    assert!(matches!(
        live_mut(&mut rt.state).app.commands().as_slice(),
        [(_, Command::Remote(Operation::Interrupt(_, retried)))] if retried == &run
    ));
}

#[test]
fn escape_during_rejected_vm_submission_does_not_block_retry() {
    let mut rt = fresh();
    click(&mut rt, "remote-send");
    let (req, _) = live_mut(&mut rt.state).app.commands().pop().unwrap();
    key(&mut rt, Key::Escape, Mods::default());
    assert!(!element(&rt, "remote-stop").focusable);
    complete(&mut rt, req, Ok(Outcome::Rejected("Busy".into())));
    assert!(live_mut(&mut rt.state).app.send_remote(VM, DRAFT));
}

#[test]
fn starring_in_a_different_boat_tab_persists_without_switching_the_thread() {
    let mut rt = fresh();
    click(&mut rt, "vm-model-trigger");
    let req = requested(&mut rt);
    complete(&mut rt, req, Ok(Outcome::Models(catalogue())));
    click(&mut rt, "model-tab-codex");
    fill(&mut rt, "vm-model-search", "codex-only");
    click(&mut rt, "model-favorite-codex-only");
    key(&mut rt, Key::Escape, Mods::default());
    let app = &live(&rt.state).app;
    assert_eq!(
        app.remote.saved.checkouts[VM].thread.provider,
        VmProvider::Pi
    );
    let saved = serde_json::to_vec(&app.snapshot().remote).unwrap();
    let mut restored = caelum_core::application::Workspace::default();
    restored.remote.saved = serde_json::from_slice(&saved).unwrap();
    assert_eq!(
        restored.vm_favorite_models(VM, VmProvider::Codex).unwrap(),
        ["codex-only"]
    );
    assert!(restored.vm_favorite_models(VM, VmProvider::Pi).is_none());
    assert!(
        app.preferences
            .favorite_models
            .values()
            .flatten()
            .all(|id| id != "codex-only")
    );
}

#[test]
fn choosing_a_then_b_only_submits_the_last_model_on_the_first_send() {
    for use_default in [false, true] {
        let mut rt = fresh();
        click(&mut rt, "vm-model-trigger");
        let req = requested(&mut rt);
        complete(&mut rt, req, Ok(Outcome::Models(catalogue())));
        assert!(rt.find("vm-model-item-codex-only").is_none());
        assert!(rt.find("vm-model-item-other:59").is_none());
        click(&mut rt, "vm-model-item-route:a");
        assert_eq!(
            live(&rt.state).app.remote.saved.checkouts[VM]
                .thread
                .model
                .as_deref(),
            Some("route:a")
        );
        click(&mut rt, "vm-model-trigger");
        fill(&mut rt, "vm-model-search", "DETAILED");
        assert!(rt.find("vm-model-item-route:a").is_none());
        key(&mut rt, Key::Enter, Mods::default());
        advance(&mut rt, 0.1);
        assert!(rt.find("model-popover").is_none());
        if use_default {
            click(&mut rt, "vm-model-trigger");
            click(&mut rt, "vm-model-refresh");
            let r = requested(&mut rt);
            complete(&mut rt, r, Err("Offline".into()));
            click(&mut rt, "vm-model-default");
        }
        let expected = (!use_default).then_some("route:b");
        let app = &mut live_mut(&mut rt.state).app;
        assert!(app.commands().is_empty());
        let t = &app.remote.saved.checkouts[VM].thread;
        assert!(t.conversation().is_none() && t.lines.is_empty());
        assert_eq!(t.draft, DRAFT);
        assert_eq!(t.model.as_deref(), expected);
        click(&mut rt, "remote-send");
        let cmds = live_mut(&mut rt.state).app.commands();
        let [(_, Command::Remote(Operation::Prompt(target, prompt)))] = cmds.as_slice() else {
            panic!("{cmds:?}")
        };
        assert_eq!(target.machine.id, "vm-example");
        assert_eq!(prompt.provider, VmProvider::Pi);
        assert_eq!(prompt.model.as_deref(), expected);
        assert!(prompt.effort.is_none());
        assert!(prompt.conversation.is_none());
        assert_eq!(prompt.text, DRAFT);
        assert!(!element(&rt, "vm-model-trigger").focusable);
    }
}

#[test]
fn a_late_catalogue_does_not_change_a_draft_and_parked_models_stay_with_their_thread() {
    let mut rt = fresh();
    let owner = live(&rt.state).app.remote.saved.checkouts[VM]
        .thread
        .editor_key(VM)
        .to_owned();
    click(&mut rt, "vm-model-trigger");
    let first = requested(&mut rt);
    complete(&mut rt, first, Err("Offline".into()));
    assert!(element(&rt, "vm-model-default").focusable);
    click(&mut rt, "vm-model-refresh");
    let retry = requested(&mut rt);
    key(&mut rt, Key::Escape, Mods::default());
    click(&mut rt, "vm-model-trigger");
    click(&mut rt, "model-tab-codex");
    click(&mut rt, "vm-model-default");
    click(&mut rt, "vm-model-trigger");
    assert!(live_mut(&mut rt.state).app.commands().is_empty());
    complete(&mut rt, retry, Ok(Outcome::Models(catalogue())));
    assert!(rt.find("vm-model-item-route:b").is_none());
    let app = &mut live_mut(&mut rt.state).app;
    assert!(matches!(app.remote.models, ModelCatalogue::Ready(_)));
    assert!(!app.set_vm_model(VM, &owner, VmProvider::Pi, Some("route:b")));
    assert!(!app.set_vm_model(VM, &owner, VmProvider::Codex, Some("route:b")));
    click(&mut rt, "vm-model-item-codex-only");
    click(&mut rt, "vm-model-trigger");
    click(&mut rt, "effort-stop-high");
    assert_eq!(
        live(&rt.state).app.remote.saved.checkouts[VM].thread.draft,
        DRAFT
    );
    // An unsent session keeps its choices even if it has no text.
    fill(&mut rt, &format!("remote-draft-{owner}"), "");
    click(&mut rt, "vm-threads");
    click(&mut rt, "new-vm-session");
    let app = &mut live_mut(&mut rt.state).app;
    assert!(app.remote.saved.checkouts[VM].thread.model.is_none());
    assert!(!app.set_vm_model(VM, &owner, VmProvider::Codex, None));
    assert!(!app.set_vm_effort(VM, &owner, VmProvider::Codex, "codex-only", None));
    click(&mut rt, "vm-threads");
    click(&mut rt, &format!("vm-thread-{owner}"));
    let t = &live(&rt.state).app.remote.saved.checkouts[VM].thread;
    assert_eq!(
        (t.draft.as_str(), t.model.as_deref()),
        ("", Some("codex-only"))
    );
    assert_eq!(t.effort.as_deref(), Some("high"));
    click(&mut rt, "vm-model-trigger");
    click(&mut rt, "model-tab-pi");
    click(&mut rt, "vm-model-default");
    let thread = &live(&rt.state).app.remote.saved.checkouts[VM].thread;
    assert_eq!(thread.provider, VmProvider::Pi);
    assert!(thread.model.is_none() && thread.effort.is_none());
    assert!(live_mut(&mut rt.state).app.commands().is_empty());
}
