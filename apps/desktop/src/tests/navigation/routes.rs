use super::*;
use crate::{
    live::{live, live_mut},
    panels::{self, Screen},
    split::{ActivePane, SplitOrientation},
};

fn assert_route_header_centred(rt: &Runtime<Workspace>) {
    let title = element(rt, "workspace-route-title");
    let centre = title.rect[1] + title.rect[3] / 2.0;
    let control = element(rt, "workspace-back");
    assert!(
        (control.rect[1] + control.rect[3] / 2.0 - centre).abs() < 0.5,
        "route control is off the title centreline: {control:?} vs {title:?}"
    );
    let ink = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&control.path) && e.key.as_deref() == Some("label"));
    if let Some(label) = ink {
        assert!(
            (label.rect[1] + label.rect[3] / 2.0 - centre).abs() < 0.5,
            "route label is off the title centreline: {label:?} vs {title:?}"
        );
    }
    let glyph = rt
        .elements()
        .into_iter()
        .find(|e| e.path.starts_with(&control.path) && e.key.as_deref() == Some("icon"))
        .expect("route control has an icon");
    assert!(
        (glyph.rect[1] + glyph.rect[3] / 2.0 - centre).abs() < 0.5,
        "route glyph is off the title centreline: {glyph:?} vs {title:?}"
    );
}

#[test]
fn route_header_centres_page_back_and_detail_close_with_the_title() {
    let page = design_runtime("worktrees", (800., 620.));
    assert_route_header_centred(&page);

    let mut detail = design_runtime("sidebar-worktrees-vercel", (1280., 1000.));
    detail.update(|s, _| panels::open_detail(live_mut(s), Screen::Worktrees));
    advance(&mut detail, 0.3);
    assert_route_header_centred(&detail);
}

#[test]
fn routed_pages_and_details_use_theme_surfaces_rules_and_ink() {
    for (light_family, dark_family) in [("caelum", "vercel"), ("vercel", "caelum")] {
        let mut rt = design_runtime("worktrees", (1280., 1000.));
        let mut detail = design_runtime("sidebar-worktrees-vercel", (1280., 1000.));
        detail.update(|s, _| panels::open_detail(live_mut(s), Screen::Worktrees));
        for runtime in [&mut rt, &mut detail] {
            runtime.update(|s, _| {
                let prefs = &mut live_mut(s).app.preferences;
                prefs.set_theme_family_for(false, light_family);
                prefs.set_theme_family_for(true, dark_family);
                prefs.accent_color = "theme".into();
            });
        }
        for dark in [false, true] {
            let mode = if dark { "dark" } else { "light" };
            let family = if dark { dark_family } else { light_family };
            for runtime in [&mut rt, &mut detail] {
                runtime.update(|s, _| live_mut(s).app.preferences.theme = mode.into());
                advance(runtime, 1.2);
            }
            let k = crate::theme::appearance(dark, family, "theme");
            let rule = if family == "vercel" {
                k.alpha(k.c.text_base, 0.12)
            } else {
                k.c.border_base
            };
            let page = element(&rt, "workspace-route");
            assert_eq!(page.fill, k.c.page, "{family} {mode} page surface");
            assert_eq!(
                element(&rt, "workspace-route-rule").fill,
                rule,
                "{family} {mode} page rule"
            );
            assert_eq!(
                element(&rt, "workspace-route-title").text_color,
                Some(k.c.text_base),
                "{family} {mode} title ink"
            );
            let back = element(&rt, "workspace-back");
            let label = rt
                .elements()
                .into_iter()
                .find(|e| e.path.starts_with(&back.path) && e.key.as_deref() == Some("label"))
                .expect("page back label");
            assert_eq!(
                label.text_color,
                Some(k.c.text_muted),
                "{family} {mode} page control ink"
            );

            let panel = element(&detail, "workspace-route");
            let expected = if family == "vercel" {
                crate::panels::inspector_surface(&k)
            } else {
                k.c.layer_01
            };
            assert_eq!(panel.fill, expected, "{family} {mode} detail surface");
            assert_eq!(
                element(&detail, "workspace-route-rule").fill,
                rule,
                "{family} {mode} detail rule"
            );
            assert_eq!(
                panel.border_color,
                (family == "vercel").then_some(rule),
                "{family} {mode} detail seam"
            );
            let main = element(&detail, "main-pane");
            let inspector = element(&detail, "inspector-pane");
            assert!(
                (panel.rect[0] - (main.rect[0] + main.rect[2])).abs() <= 1.0,
                "{family} {mode} detail is not flush with the main pane: {panel:?} vs {main:?}"
            );
            assert!(
                (panel.rect[2] - inspector.rect[2]).abs() <= 1.0
                    && (panel.rect[3] - inspector.rect[3]).abs() <= 1.0,
                "{family} {mode} detail does not fill the inspector: {panel:?} vs {inspector:?}"
            );
        }
    }
}

#[test]
fn vercel_timeline_docks_on_the_shell_and_becomes_a_page_when_narrow() {
    for (size, page) in [((1280., 1000.), false), ((800., 620.), true)] {
        let rt = design_runtime("vercel-timeline", size);
        let k = crate::theme::appearance(true, "vercel", "theme");
        let rule = k.alpha(k.c.text_base, 0.12);
        let route = element(&rt, "workspace-route");
        assert_eq!(
            route.fill,
            if page {
                k.c.page
            } else {
                crate::panels::inspector_surface(&k)
            },
            "timeline surface at {size:?}"
        );
        assert_eq!(
            route.border_color,
            (!page).then_some(rule),
            "timeline seam at {size:?}"
        );
        assert!(route.visible[2] > 0.0 && route.visible[3] > 0.0);
    }
}

#[test]
fn escape_closes_timeline_after_editing_without_stopping_the_turn() {
    let mut rt = design_runtime("timeline", (1280., 1000.));
    rt.update(|s, _| {
        let session = &mut live_mut(s).app.sessions[0];
        session.conversation.set_working(true);
    });
    fill(&mut rt, "live-draft-0", "Keep this draft");
    key(&mut rt, Key::Escape, Mods::default());
    let l = live(&rt.state);
    assert!(l.panels.overlay().is_none());
    assert!(!l.app.sessions[0].stopping());
    assert_eq!(l.drafts[0].text, "Keep this draft");
}

#[test]
fn page_back_keeps_its_home_vm_or_review_origin() {
    for (scene, base) in [
        ("home", Screen::Home),
        ("remote-working", Screen::Remote),
        ("review", Screen::Review),
    ] {
        let mut rt = design_runtime(scene, (800., 620.));
        if base == Screen::Remote {
            rt.update(|s, _| crate::remote::scene(s, scene));
        }
        let l = live(&rt.state);
        assert_eq!(l.panels.screen, base);
        let selected = l.app.selected;
        let remote = l.app.remote.saved.selected.clone();
        let review = l.panels.review.clone();
        rt.update(|s, _| panels::open_page(live_mut(s), Screen::Settings));
        advance(&mut rt, 0.3);
        click(&mut rt, "workspace-back");
        let l = live(&rt.state);
        assert!(l.panels.route_id().is_none());
        assert_eq!((l.panels.screen, l.app.selected), (base, selected));
        assert_eq!(l.app.remote.saved.selected, remote);
        assert_eq!(l.panels.review, review);
    }
}

#[test]
fn temporary_reader_keeps_draft_and_open_or_closed_inspector_across_resize() {
    for previous in [None, Some(Screen::Files), Some(Screen::Changes)] {
        let mut rt = design_runtime("shells", (1280., 900.));
        if let Some(previous) = previous {
            rt.update(|s, _| panels::show(s, previous));
        }
        rt.update(|s, _| {
            let l = live_mut(s);
            l.drafts[0].replace_text("Continue drafting");
            l.drafts[0].set_selection(2, 7);
        });
        click(&mut rt, "view-shell-output");
        let initial = live(&rt.state).panels.route_id();
        assert!(initial.is_some());
        assert_eq!(element(&rt, "workspace-route").role, "region");
        assert!(!live(&rt.state).app.conversation_hidden);
        assert!(rt.find("live-draft-0").is_some());
        rt.set_viewport((800., 620.), 1.);
        advance(&mut rt, 0.4);
        assert_eq!(initial, live(&rt.state).panels.route_id());
        assert!(live(&rt.state).app.conversation_hidden);
        assert!(rt.find("live-draft-0").is_none());
        assert_eq!(
            element(&rt, "workspace-back").label.as_deref(),
            Some("Back")
        );
        rt.update(|s, _| crate::shells::open(s, 0, "shell_fixture".into()));
        advance(&mut rt, 0.3);
        click(&mut rt, "workspace-back");
        assert!(live(&rt.state).panels.route_id().is_none());
        assert_eq!(rt.state.inspector.is_open(), previous.is_some());
        if let Some(previous) = previous {
            assert_eq!(live(&rt.state).panels.inspector, previous);
        }
        if previous == Some(Screen::Changes) {
            assert!(rt.find("changes-diff").is_some());
        }
        let editor = &live(&rt.state).drafts[0];
        assert_eq!(editor.text, "Continue drafting");
        assert_eq!((editor.anchor, editor.focus), (2, 7));
    }
}

#[test]
fn a_page_can_return_to_a_split_owned_detail_and_a_picker_closes_first() {
    let mut rt = design_runtime("shells", (1280., 900.));
    rt.update(|s, _| crate::split::open_session(s, 1, SplitOrientation::Horizontal));
    advance(&mut rt, 0.3);
    fill(&mut rt, "live-draft-1", "Secondary draft");
    rt.update(|s, _| crate::shells::open(s, 0, "shell_fixture".into()));
    advance(&mut rt, 0.2);
    let reader = live(&rt.state).panels.route_id();
    assert!(element(&rt, "split-secondary-pane").visible[2] > 0.);
    rt.update(|s, _| panels::open_page(live_mut(s), Screen::Settings));
    advance(&mut rt, 0.2);
    assert!(rt.find("live-draft-1").is_none());
    rt.update(|s, _| crate::palette::open(s));
    key(&mut rt, Key::Escape, Mods::default());
    assert_eq!(live(&rt.state).panels.overlay(), Some(Screen::Settings));
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    assert_eq!(live(&rt.state).panels.route_id(), reader);
    click(&mut rt, "workspace-back");
    let l = live(&rt.state);
    assert_eq!(l.split.active, ActivePane::Secondary);
    assert_eq!(l.drafts[1].text, "Secondary draft");
    assert!(element(&rt, "live-draft-1").focused);
}
