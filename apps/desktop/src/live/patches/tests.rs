use super::*;
use caelum_core::application::{Entry, EntryKind};
use rune_kit::diff::{LineRange, LineRef, Side};
use serde_json::json;
use std::collections::HashSet;

fn fixture() -> (Live, Key) {
    let mut state = crate::evaluation::design();
    crate::evaluation::scene(&mut state, "patch-short");
    let mut live = state.live.take().unwrap();
    let key = (0, "opencode-tool-patch".to_owned());
    live.visible_entries.insert(key.clone());
    (live, key)
}

fn entry<'a>(live: &'a mut Live, key: &Key) -> &'a mut Entry {
    live.app.sessions[key.0]
        .conversation
        .entries
        .iter_mut()
        .find(|e| e.id == key.1)
        .unwrap()
}

#[test]
fn codex_headerless_hunks_open_in_separate_native_file_previews() {
    use caelum_core::application::Provider;

    let (mut live, _) = fixture();
    let key = (0, "codex-changes".to_owned());
    live.app.sessions[0].conversation.history(
        Provider::Codex,
        &[
            json!({"status":"completed","items":[{"id":"changes","type":"fileChange","changes":[
                {"path":"src/timer.rs","diff":"@@ -1 +1 @@\n-old\n+new"},
                {"path":"src/clock.rs","diff":"@@ -5 +5 @@\n-before\n+after"}
            ]}]}),
        ],
        false,
    );
    live.visible_entries = HashSet::from([key.clone()]);
    assert!(live.sync_patches());
    let files = live.patches[&key].diff.files();
    assert_eq!(files.len(), 2);
    assert_eq!(files[0].path(), "src/timer.rs");
    assert_eq!(files[1].path(), "src/clock.rs");
}

#[test]
fn unchanged_patch_inputs_preserve_native_state_through_output_and_status_updates() {
    let (mut live, key) = fixture();
    assert!(live.sync_patches());
    let selection = Some(LineRange::line(0, LineRef::new(Side::New, 1)));
    let document = live.patches.get_mut(&key).unwrap();
    document.diff.set_selection(selection);
    document.diff.set_collapsed(0, true);
    let e = entry(&mut live, &key);
    e.output = "large streaming output\n".repeat(8192);
    e.error = "tool failed".into();
    e.metadata = json!({"durationMs":4000,"ended":5000});
    assert!(!live.sync_patches());
    assert_eq!(live.patches[&key].diff.selection(), selection);
    assert!(live.patches[&key].diff.collapsed(0));

    let mut older = entry(&mut live, &key).clone();
    older.id = "older-patch".into();
    live.app.sessions[0].conversation.entries.insert(0, older);
    assert!(!live.sync_patches());
    assert_eq!(live.patches[&key].diff.selection(), selection);
    assert!(live.patches[&key].diff.collapsed(0));

    let original = entry(&mut live, &key).input.clone();
    entry(&mut live, &key).input = original.replace("session.rs", "another.rs");
    assert_eq!(entry(&mut live, &key).input.len(), original.len());
    assert!(live.sync_patches());
    assert_eq!(live.patches[&key].diff.files()[0].path(), "src/another.rs");
    entry(&mut live, &key).input = "{}".into();
    assert!(live.sync_patches());
    assert!(!live.patches.contains_key(&key));
    assert!(!live.sync_patches());
    entry(&mut live, &key).input = original;
    assert!(live.sync_patches());
}

#[test]
fn collapse_navigation_and_history_replacement_keep_inputs_owned_by_their_session() {
    let (mut live, key) = fixture();
    assert!(live.sync_patches());
    live.collapsed_patches.insert(key.clone());
    entry(&mut live, &key).input = json!({"path":"new.rs","patch":"-old\n+new\n"}).to_string();
    assert!(!live.sync_patches());
    assert_eq!(live.patches[&key].diff.files()[0].path(), "src/session.rs");
    live.collapsed_patches.remove(&key);
    assert!(live.sync_patches());
    assert_eq!(live.patches[&key].diff.files()[0].path(), "new.rs");

    let mut other = entry(&mut live, &key).clone();
    other.input = json!({"path":"other.rs","patch":"-a\n+b\n"}).to_string();
    live.app.sessions[1].conversation.entries = vec![other];
    let second = (1, key.1.clone());
    live.visible_entries = HashSet::from([second.clone()]);
    assert!(live.sync_patches());
    assert_eq!(live.patches[&second].diff.files()[0].path(), "other.rs");
    assert_eq!(live.patches[&key].diff.files()[0].path(), "new.rs");
    assert!(!live.patch_inputs.values.contains_key(&key));

    let row = entry(&mut live, &second);
    *row = Entry::new(row.id.clone(), EntryKind::Assistant, row.text.clone(), true);
    assert!(live.sync_patches());
    assert!(!live.patches.contains_key(&second));
    live.visible_entries = HashSet::from([key.clone()]);
    assert!(!live.sync_patches());
    live.app.sessions[0].conversation.entries.clear();
    assert!(live.sync_patches());
    assert!(!live.patches.contains_key(&key));
}

#[test]
fn input_cache_bounds_entries_and_bytes_and_reclaims_offscreen_content() {
    let (mut live, key) = fixture();
    let e = entry(&mut live, &key);
    let mut cache = Inputs::default();
    e.input = "x".repeat(MAX_BYTES / 2);
    for n in 0..MAX_ENTRIES * 2 {
        cache.remember(&(n, "tool".into()), n, e);
        assert!(cache.bytes <= MAX_BYTES);
    }
    assert_eq!(cache.values.len(), 1);
    cache.retain(|_| false);
    assert_eq!(cache.bytes, 0);
    e.input = "{}".into();
    for n in 0..MAX_ENTRIES * 2 {
        cache.remember(&(n, "tool".into()), n, e);
    }
    assert_eq!(cache.values.len(), MAX_ENTRIES);

    e.input = "x".repeat(MAX_BYTES);
    cache.remember(&(0, "tool".into()), 0, e);
    e.input = "{}".into();
    assert!(!cache.unchanged(&(0, "tool".into()), 0, e));
    cache.retain(|_| false);
    assert_eq!(cache.bytes, 0);
}

#[test]
fn tool_identity_changes_invalidate_previews_with_identical_input() {
    let (mut live, key) = fixture();
    entry(&mut live, &key).name = "shell".into();
    assert!(!live.sync_patches());
    entry(&mut live, &key).name = "edit".into();
    assert!(live.sync_patches());
    assert!(live.patches.contains_key(&key));
    let original = entry(&mut live, &key).clone();
    *entry(&mut live, &key) = Entry::new(
        original.id.clone(),
        EntryKind::Reasoning,
        String::new(),
        false,
    );
    assert!(live.sync_patches());
    assert!(!live.patches.contains_key(&key));
    *entry(&mut live, &key) = original;
    assert!(live.sync_patches());
}

#[test]
fn split_scroll_defers_new_patches_and_retains_both_panes_under_cache_pressure() {
    let (mut live, primary) = fixture();
    live.sync_editors();
    live.window_width.set(1400.);
    live.split
        .deck
        .push(crate::split::SecondaryPane::Session(1));
    let secondary = (1, primary.1.clone());
    let patch = entry(&mut live, &primary).clone();
    live.app.sessions[1].conversation.entries = vec![patch];
    let mut tx = Tx::default();
    let mut pos = rune::ScrollPos::default();
    pos.max[1] = 500.;
    live.reading[1].position.set(pos);
    assert!(live.sync_patches_for_poll(&mut tx));
    live.secondary_visible_entries.insert(secondary.clone());
    pos.offset[1] = 100.;
    live.reading[1].position.set(pos);
    assert!(!live.sync_patches_for_poll(&mut tx));
    assert!(!live.patches.contains_key(&secondary));
    for i in 0..MAX_ENTRIES {
        live.patches.entry((i, "offscreen".into())).or_default();
    }
    live.clock += 0.1;
    assert!(live.sync_patches_for_poll(&mut tx));
    assert_eq!(live.patches.len(), 2);
    for key in [primary, secondary] {
        assert_eq!(live.patches[&key].diff.files()[0].path(), "src/session.rs");
    }
}

#[test]
fn scroll_motion_defers_patch_hydration_until_scroll_settles() {
    let scroll = |y: f32| {
        let mut pos = rune::ScrollPos::default();
        pos.offset[1] = y;
        pos.max[1] = 1000.0;
        pos
    };
    let (mut live, key) = fixture();
    live.sync_editors();
    live.visible_entries.clear();
    live.clock = 1.0;
    live.reading[0].position.set(scroll(200.0));
    let mut tx = rune::Tx::default();
    assert!(!live.sync_patches_for_poll(&mut tx));

    live.visible_entries.insert(key.clone());
    live.clock = 1.016;
    live.reading[0].position.set(scroll(240.0));
    assert!(
        !live.sync_patches_for_poll(&mut tx),
        "active scroll must not commit patch hydration mid-scroll"
    );
    assert!(!live.patches.contains_key(&key));

    live.clock = 1.05;
    assert!(
        !live.sync_patches_for_poll(&mut tx),
        "hydration waits until the settle deadline elapses"
    );
    assert!(!live.patches.contains_key(&key));

    live.clock = 1.1;
    assert!(
        live.sync_patches_for_poll(&mut tx),
        "once scroll settles, visible patches hydrate"
    );
    assert!(live.patches.contains_key(&key));
}
