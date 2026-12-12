use super::*;
use crate::live::{live, live_mut};

#[test]
fn session_search_navigates_distant_results_without_switching_until_enter() {
    let mut rt = design_runtime("session-feed-many", (800., 620.));
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "historical rune");
    assert!(element(&rt, "live-session-6").item_selected);
    key(&mut rt, Key::Up, Mods::default());
    advance(&mut rt, 0.4);
    let last = element(&rt, "live-session-2005");
    assert!(last.item_selected && last.visible[3] > 0.);
    assert!(element(&rt, "session-search").focused);
    assert_eq!(live(&rt.state).app.selected, Some(0));
    rt.update(|s, _| live_mut(s).app.sessions[2005].title = "Renamed".into());
    advance(&mut rt, 0.1);
    key(&mut rt, Key::Enter, Mods::default());
    assert_eq!(live(&rt.state).app.selected, Some(0));
    click(&mut rt, "session-search-clear");
    assert!(element(&rt, "session-search").focused);
    assert!(rt.find("session-search-clear").is_none());
    fill(&mut rt, "session-search", "  historical   rune  ");
    assert!(element(&rt, "live-session-6").item_selected);
    key(&mut rt, Key::Down, Mods::default());
    advance(&mut rt, 0.2);
    assert!(element(&rt, "live-session-7").item_selected);
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).app.selected, Some(7));
    assert!(rt.find("session-search").is_none());
    assert!(element(&rt, "live-session-7").item_selected);
}

#[test]
fn a_refresh_cannot_redirect_the_first_sidebar_match_or_replace_the_other_pane() {
    let mut rt = design_runtime("session-feed", (1280., 900.));
    fill(&mut rt, "live-draft-0", "Keep on the left");
    rt.update(|s, _| {
        let l = live_mut(s);
        for i in [3, 4] {
            l.app.sessions[i].title = format!("Shared search result {i}");
        }
        crate::split::open_session(s, 1, crate::split::SplitOrientation::Vertical);
    });
    advance(&mut rt, 0.3);
    fill(&mut rt, "live-draft-1", "Keep on the right");
    click(&mut rt, "search-sessions");
    fill(&mut rt, "session-search", "shared search");
    let (first, remaining) = if element(&rt, "live-session-3").item_selected {
        (3, 4)
    } else {
        assert!(element(&rt, "live-session-4").item_selected);
        (4, 3)
    };
    rt.update(|s, _| live_mut(s).app.sessions[first].title = "Renamed".into());
    advance(&mut rt, 0.2);
    key(&mut rt, Key::Enter, Mods::default());
    assert!(element(&rt, "session-search").focused);
    assert_eq!(live(&rt.state).secondary_session(), Some(1));
    key(&mut rt, Key::Down, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    assert_eq!(live(&rt.state).secondary_session(), Some(remaining));
    rt.update(|s, _| crate::palette::open(s));
    advance(&mut rt, 0.2);
    fill(&mut rt, "palette-search", "Renamed");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.3);
    let l = live(&rt.state);
    assert_eq!(l.secondary_session(), Some(first));
    assert_eq!(l.app.selected, Some(0));
    assert_eq!(l.drafts[0].text, "Keep on the left");
    assert_eq!(l.drafts[1].text, "Keep on the right");
    assert!(element(&rt, &format!("live-draft-{first}")).focused);
}
