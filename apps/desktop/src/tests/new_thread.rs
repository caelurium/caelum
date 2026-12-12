use super::*;
use crate::live::{live, live_mut};
use crate::split::{ActivePane, SecondaryPane, SplitOrientation};
use caelum_core::application::{Provider, Scope};

#[test]
fn boat_new_thread_keeps_the_displayed_unsent_editor() {
    use caelum_core::remote::VmProvider;

    let id = "checkout-example";
    for provider in [VmProvider::Pi, VmProvider::Codex] {
        let mut rt = design_runtime("", (800., 620.));
        rt.update(|s, _| {
            crate::remote::scene(s, "remote-model-draft");
            let checkout = live_mut(s).app.remote.saved.checkouts.get_mut(id).unwrap();
            checkout.thread.provider = provider;
            if provider == VmProvider::Pi {
                checkout.thread.local_id = Some("pi-draft".into());
            }
        });
        advance(&mut rt, 0.2);
        let before = live(&rt.state).app.remote.saved.checkouts[id]
            .thread
            .clone();
        let field = format!("remote-draft-{}", before.editor_key(id));
        assert!(!before.draft.is_empty());

        click(&mut rt, "thread-tabs-new");
        key(
            &mut rt,
            Key::Command('n'),
            Mods {
                cmd: true,
                ..Default::default()
            },
        );
        advance(&mut rt, 0.2);

        let l = live(&rt.state);
        assert_eq!(l.panels.screen, crate::panels::Screen::Remote);
        assert_eq!(l.app.remote.saved.checkouts[id].thread, before);
        assert!(l.app.remote.saved.checkouts[id].other_threads.is_empty());
        assert!(element(&rt, &field).focused);
    }
}

#[test]
fn split_secondary_new_thread_keeps_the_focused_draft_and_hidden_primary() {
    let mut rt = live_runtime_size((1280.0, 1000.0));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[1].scope.provider = Provider::Codex;
        l.app.sessions[0].title = "Review the provider adapters".into();
        l.app.sessions[0].draft = "Hidden primary work".into();
        l.drafts[0].replace_text("Hidden primary work");
    });
    rt.update(|s, _| crate::split::open_session(s, 1, SplitOrientation::Vertical));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[1].draft = "Focused secondary draft".into();
        l.drafts[1].replace_text("Focused secondary draft");
    });
    advance(&mut rt, 0.2);
    let before = live(&rt.state).app.sessions.len();
    assert_eq!(live(&rt.state).split.active, ActivePane::Secondary);

    key(
        &mut rt,
        Key::Command('n'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(0), "the hidden primary stays selected");
    assert_eq!(l.app.sessions.len(), before, "the focused draft is reused");
    assert_eq!(l.app.sessions[0].title, "Review the provider adapters");
    assert_eq!(l.app.sessions[0].draft, "Hidden primary work");
    assert_eq!(l.app.sessions[1].draft, "Focused secondary draft");
    assert_eq!(l.drafts[1].text, "Focused secondary draft");
    assert_eq!(l.split.active, ActivePane::Secondary);
    assert_eq!(
        l.split.visible_secondary(),
        Some(&SecondaryPane::Session(1))
    );
}

#[test]
fn palette_general_chat_opens_in_the_focused_split_with_both_project_drafts_kept() {
    let mut rt = design_runtime("session-feed", (800., 620.));
    fill(&mut rt, "live-draft-0", "Keep the first draft");
    rt.update(|s, _| crate::split::open_session(s, 3, SplitOrientation::Horizontal));
    advance(&mut rt, 0.2);
    fill(&mut rt, "live-draft-3", "Return to the rune checkout");
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    let recent = element(&rt, "palette-item-3");
    assert_eq!(
        recent.label.as_deref(),
        Some("Keep keyboard focus in the editor")
    );
    assert!(recent.visible[3] >= recent.rect[3] - 1.);
    fill(&mut rt, "palette-search", "New general chat");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    let l = live(&rt.state);
    let new = l.secondary_session().unwrap();
    assert_eq!(l.app.selected, Some(0));
    assert!(l.app.sessions[new].unbound);
    assert!(element(&rt, &format!("live-draft-{new}")).focused);
    assert_eq!(l.drafts[0].text, "Keep the first draft");
    click(&mut rt, "split-target-offscreen-3");
    assert_eq!(
        element(&rt, "live-draft-3").text.as_deref(),
        Some("Return to the rune checkout")
    );
}

#[test]
fn general_new_thread_keeps_the_displayed_nonempty_draft() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| crate::live::new_general_session(s));
    advance(&mut rt, 0.2);
    let index = live(&rt.state).app.selected.unwrap();
    fill(
        &mut rt,
        &format!("live-draft-{index}"),
        "Keep this general draft",
    );
    let before = live(&rt.state).app.sessions.len();

    click(&mut rt, "thread-tabs-new");
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    assert_eq!(l.app.selected, Some(index));
    assert_eq!(l.app.sessions.len(), before, "no extra scratch session");
    assert_eq!(l.app.sessions[index].draft, "Keep this general draft");
    assert_eq!(l.drafts[index].text, "Keep this general draft");
}

#[test]
fn home_new_thread_does_not_reuse_a_hidden_general_draft() {
    let mut rt = live_runtime_size((800.0, 620.0));
    rt.update(|s, _| crate::live::new_general_session(s));
    advance(&mut rt, 0.2);
    let hidden = live(&rt.state).app.selected.unwrap();
    fill(
        &mut rt,
        &format!("live-draft-{hidden}"),
        "Hidden general draft",
    );
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.home.draft.project = None;
        l.app.home.draft.provider = Some(Provider::Codex);
    });
    click(&mut rt, "nav-home");
    advance(&mut rt, 0.2);
    let before = live(&rt.state).app.sessions.len();

    click(&mut rt, "thread-tabs-new");
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    let fresh = l.app.selected.unwrap();
    assert_ne!(fresh, hidden, "Home does not own the hidden conversation");
    assert_eq!(l.app.sessions.len(), before + 1);
    assert_eq!(l.app.sessions[hidden].draft, "Hidden general draft");
    assert!(l.app.sessions[fresh].unbound);
    assert_eq!(l.app.sessions[fresh].title, "New session");
    assert!(l.app.sessions[fresh].draft.is_empty());
}

#[test]
fn sidebar_project_new_session_does_not_reuse_the_displayed_draft() {
    let mut rt = live_runtime_size((800.0, 620.0));
    fill(&mut rt, "live-draft-0", "Displayed project draft");
    let before = live(&rt.state).app.sessions.len();

    click(&mut rt, "new-session");
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    let fresh = l.app.selected.unwrap();
    assert_ne!(fresh, 0, "an explicit project create starts its own thread");
    assert_eq!(l.app.sessions.len(), before + 1);
    assert_eq!(l.app.sessions[0].draft, "Displayed project draft");
    assert_eq!(l.app.sessions[fresh].title, "New session");
    assert!(l.app.sessions[fresh].draft.is_empty());
}

#[test]
fn native_new_thread_from_secondary_keeps_the_focused_unsent_draft() {
    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "native-connected"));
    advance(&mut rt, 0.2);
    let primary = live(&rt.state).app.selected.unwrap();
    click(&mut rt, "thread-tabs-new");
    advance(&mut rt, 0.2);
    let secondary = live(&rt.state).app.selected.unwrap();
    assert_ne!(secondary, primary, "the new native draft gets its own slot");
    fill(
        &mut rt,
        &format!("live-draft-{secondary}"),
        "Focused native draft",
    );
    rt.update(|s, _| live_mut(s).app.select(primary));
    rt.update(|s, _| crate::split::open_session(s, secondary, SplitOrientation::Vertical));
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).split.active, ActivePane::Secondary);
    let before = live(&rt.state).app.sessions.len();

    key(
        &mut rt,
        Key::Command('n'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    assert_eq!(
        l.app.selected,
        Some(primary),
        "the hidden primary stays selected"
    );
    assert_eq!(
        l.app.sessions.len(),
        before,
        "the focused native draft is reused"
    );
    assert_eq!(
        l.app.sessions[primary].draft,
        "Check the tests for this change."
    );
    assert_eq!(l.app.sessions[secondary].draft, "Focused native draft");
    assert_eq!(l.drafts[secondary].text, "Focused native draft");
    assert_eq!(l.split.active, ActivePane::Secondary);
    assert_eq!(
        l.split.visible_secondary(),
        Some(&SecondaryPane::Session(secondary))
    );
}

#[test]
fn runner_new_thread_from_secondary_does_not_select_the_hidden_primary() {
    let mut rt = design_runtime("", (1280.0, 1000.0));
    rt.update(|s, _| crate::remote::scene(s, "remote-runner"));
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Escape, Mods::default());
    let mut ids = (0, 0);
    rt.update(|s, _| {
        let l = live_mut(s);
        let scope = Scope {
            project: "boat://checkout/checkout-example/opencode".into(),
            provider: Provider::OpenCode,
        };
        let primary = l.app.new_session(scope.clone());
        let secondary = l.app.new_session(scope);
        l.sync_editors();
        l.app.sessions[primary].title = "Review the provider adapters".into();
        l.app.sessions[primary].draft = "Hidden primary runner work".into();
        l.drafts[primary].replace_text("Hidden primary runner work");
        l.app.sessions[secondary].draft = "Focused runner draft".into();
        l.drafts[secondary].replace_text("Focused runner draft");
        l.app.select(primary);
        l.panels.clear_routes();
        l.panels.set_overlay(None);
        l.panels.screen = crate::panels::Screen::Conversation;
        l.sync_editors();
        ids = (primary, secondary);
    });
    let (primary, secondary) = ids;
    rt.update(|s, _| crate::split::open_session(s, secondary, SplitOrientation::Vertical));
    advance(&mut rt, 0.2);
    let before = live(&rt.state).app.sessions.len();

    key(
        &mut rt,
        Key::Command('n'),
        Mods {
            cmd: true,
            ..Default::default()
        },
    );
    advance(&mut rt, 0.2);

    let l = live(&rt.state);
    assert_eq!(
        l.app.selected,
        Some(primary),
        "the hidden primary selection is untouched"
    );
    assert_eq!(
        l.app.sessions.len(),
        before,
        "the focused runner draft is reused"
    );
    assert_eq!(l.app.sessions[primary].draft, "Hidden primary runner work");
    assert_eq!(l.app.sessions[secondary].draft, "Focused runner draft");
    assert_eq!(l.split.active, ActivePane::Secondary);
    assert_eq!(
        l.split.visible_secondary(),
        Some(&SecondaryPane::Session(secondary))
    );
}
