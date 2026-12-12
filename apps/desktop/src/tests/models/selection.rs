use super::*;
use crate::live::{live, live_mut};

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
