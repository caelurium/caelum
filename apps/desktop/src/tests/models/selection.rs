use super::*;
use crate::live::{live, live_mut};

#[test]
fn favorites_disambiguate_equal_ids_and_respect_provider_switching() {
    use caelum_core::application::{Provider, Scope};
    let mut rt = grouped_runtime((800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let session = &mut app.sessions[1];
        session.remote_id = Some("existing".into());
        session.conversation.set_working(true);
        let codex = Scope { provider: Provider::Codex, project: session.scope.project.clone() };
        app.choices.insert(codex, serde_json::from_value(serde_json::json!({
            "models": [{"id":"openai/gpt-shared","name":"GPT Shared","efforts":[{"id":"deep","name":"Deep"}]}],
            "agents": []
        })).unwrap());
        for provider in ["codex", "opencode"] {
            app.preferences.favorite_models.insert(provider.into(), vec!["openai/gpt-shared".into()]);
        }
    });
    click(&mut rt, "model-filter-favorites");
    let codex = "model-item-codex-openai/gpt-shared";
    let opencode = "model-item-opencode-openai/gpt-shared";
    assert!(rt.find(codex).is_none());
    assert!(element(&rt, opencode).focusable);
    rt.update(|s, _| live_mut(s).app.sessions[1].conversation.set_working(false));
    advance(&mut rt, 0.2);
    assert!(element(&rt, codex).focusable);
    let (x, y) = rt.find(opencode).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    assert!(rt.find("effort-content").is_none());
    let list = element(&rt, "model-scroll").rect;
    let (x, y) = rt.find(codex).unwrap();
    rt.pointer_move(x, y);
    advance(&mut rt, 0.2);
    assert_eq!(element(&rt, "model-scroll").rect, list);
    assert!(element(&rt, codex).item_selected);
    assert!(!element(&rt, opencode).item_selected);
    assert_eq!(
        live(&rt.state).app.sessions[1].scope.provider,
        Provider::OpenCode
    );
    click(&mut rt, "effort-stop-deep");
    let session = &live(&rt.state).app.sessions[1];
    assert_eq!(session.scope.provider, Provider::Codex);
    assert_eq!(session.options.model.as_deref(), Some("openai/gpt-shared"));
    assert_eq!(session.options.effort.as_deref(), Some("deep"));
    assert!(element(&rt, "live-draft-1").focused);
}

#[test]
fn quick_select_tracks_visible_models_after_scroll_and_search() {
    let mut rt = design_runtime("models", (800., 620.));
    let cmd = Mods {
        cmd: true,
        ..Default::default()
    };
    let ninth = element(&rt, "model-item-opencode-go/minimax-m2");
    assert!(rt.elements().iter().any(|e| e.path.starts_with(&ninth.path)
        && e.text.as_deref() == Some(crate::ui::shortcut("⌘9").as_ref())
        && e.visible[3] > 0.));
    key(&mut rt, Key::Command('9'), cmd);
    assert_eq!(
        live(&rt.state).app.sessions[0].options.model.as_deref(),
        Some("opencode-go/minimax-m2")
    );
    click(&mut rt, "model-trigger");
    assert!(rt.find("effort-content").is_none());
    rt.update(|_, tx| tx.scroll_to_instant("model-scroll", 0., 8. * 32.));
    advance(&mut rt, 0.2);
    let first = element(&rt, "model-item-opencode/llama-4-maverick");
    assert!(rt.elements().iter().any(|e| e.path.starts_with(&first.path)
        && e.text.as_deref() == Some(crate::ui::shortcut("⌘1").as_ref())
        && e.visible[3] > 0.));
    key(&mut rt, Key::Command('1'), cmd);
    assert_eq!(
        live(&rt.state).app.sessions[0].options.model.as_deref(),
        Some("opencode/llama-4-maverick")
    );
    assert!(live(&rt.state).app.sessions[0].options.effort.is_none());
    click(&mut rt, "model-trigger");
    fill(&mut rt, "model-search", "gpt-5.4");
    key(&mut rt, Key::Command('9'), cmd);
    assert!(live(&rt.state).models.is_open());
    key(&mut rt, Key::Command('2'), cmd);
    assert_eq!(
        live(&rt.state).app.sessions[0].options.model.as_deref(),
        Some("openai/gpt-5.4-mini")
    );
    assert!(element(&rt, "live-draft-0").focused);
}

#[test]
fn keyboard_highlights_preview_reasoning_without_changing_the_draft() {
    let mut rt = design_runtime("models", (800., 620.));
    let original = live(&rt.state).app.sessions[0].options.clone();
    let list = element(&rt, "model-scroll").rect;
    key(&mut rt, Key::Down, Mods::default());
    assert!(element(&rt, "model-item-opencode-go/kimi-k2.5").item_selected);
    assert!(rt.find("effort-content").is_none());
    assert_eq!(element(&rt, "model-scroll").rect, list);
    key(&mut rt, Key::Up, Mods::default());
    assert!(element(&rt, "effort-stop-high").item_selected);
    key(&mut rt, Key::Right, Mods::default());
    key(&mut rt, Key::Down, Mods::default());
    assert!(element(&rt, "effort-stop-xhigh").focused);
    key(&mut rt, Key::Escape, Mods::default());
    assert!(element(&rt, "live-draft-0").focused);
    assert_eq!(live(&rt.state).app.sessions[0].options, original);
}

#[test]
fn model_navigation_skips_unavailable_rows_and_never_substitutes_a_removed_choice() {
    let mut rt = grouped_runtime((800., 620.));
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        app.preferences
            .favorite_models
            .insert("opencode".into(), vec!["missing/shared".into()]);
    });
    fill(&mut rt, "model-search", "shared");
    for _ in 0..2 {
        key(&mut rt, Key::Down, Mods::default());
    }
    assert!(element(&rt, "model-item-opencode-go/gpt-shared").item_selected);
    assert!(!element(&rt, "model-item-missing/shared").item_selected);
    rt.update(|s, _| {
        let app = &mut live_mut(s).app;
        let scope = &app.sessions[1].scope;
        app.choices
            .get_mut(scope)
            .unwrap()
            .models
            .retain(|m| m.id != "opencode-go/gpt-shared");
    });
    key(&mut rt, Key::Enter, Mods::default());
    assert!(live(&rt.state).models.is_open());
    key(&mut rt, Key::Up, Mods::default());
    key(&mut rt, Key::Enter, Mods::default());
    assert!(!live(&rt.state).models.is_open());
    assert_eq!(
        live(&rt.state).app.sessions[1].options.model.as_deref(),
        Some("openai/gpt-shared")
    );
}

#[test]
fn default_save_feedback_follows_the_current_model_instead_of_the_search_cursor() {
    let mut rt = grouped_runtime((800., 620.));
    fill(&mut rt, "model-search", "kimi");
    assert!(rt.find("save-provider-defaults").is_none());
    click(&mut rt, "model-search-clear");
    click(&mut rt, "save-provider-defaults");
    assert_eq!(
        element(&rt, "provider-defaults-saved").label.as_deref(),
        Some("GPT Shared · OpenAI saved as default")
    );
    assert!(element(&rt, "model-search").focused);
    key(&mut rt, Key::Escape, Mods::default());
    advance(&mut rt, 0.2);
    click(&mut rt, "model-trigger");
    assert!(rt.find("provider-defaults-saved").is_some());
    fill(&mut rt, "model-search", "kimi");
    key(&mut rt, Key::Enter, Mods::default());
    advance(&mut rt, 0.2);
    click(&mut rt, "model-trigger");
    assert!(rt.find("save-provider-defaults").is_some());
    let app = &live(&rt.state).app;
    assert_eq!(
        app.provider_options(&app.sessions[1].scope)
            .unwrap()
            .model
            .as_deref(),
        Some("openai/gpt-shared")
    );
}
