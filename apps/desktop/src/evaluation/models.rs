use crate::{Workspace, panels, settings};
use caelum_core::application::Provider;
use serde_json::json;

fn antigravity(l: &mut crate::live::Live) {
    let mut scope = l.app.sessions[0].scope.clone();
    scope.provider = Provider::Antigravity;
    l.app.choices.insert(
        scope,
        serde_json::from_value(json!({
            "models": [{"id":"gemini-4-neon", "name":"Gemini 4 Neon", "efforts":[
                {"id":"low", "name":"Low"}, {"id":"high", "name":"High"}
            ]}],
            "defaultModel": "gemini-4-neon",
            "agents": [
                {"id":"default", "name":"Default"}, {"id":"accept-edits", "name":"Accept edits"},
                {"id":"auto", "name":"Auto"}, {"id":"plan", "name":"Plan"}
            ]
        }))
        .unwrap(),
    );
}

pub(super) fn modes(s: &mut Workspace) {
    super::scene(s, "provider-agents");
    let l = crate::live::live_mut(s);
    antigravity(l);
    l.panels.settings_provider = Provider::Antigravity;
}

pub(super) fn acp_composer(s: &mut Workspace) {
    super::scene(s, "composer-empty");
    let l = crate::live::live_mut(s);
    antigravity(l);
    let session = &mut l.app.sessions[0];
    session.scope.provider = Provider::Antigravity;
    session.options.agent = Some("accept-edits".into());
    session.options.model = Some("gemini-4-neon".into());
    session.options.effort = Some("high".into());
    session.remote_id = Some("acp-parent".into());
    let project_path = session.scope.project.clone();
    l.app.apply(caelum_core::application::Event::Antigravity(caelum_protocol::AntigravityEvent {
        project_path,
        session_id: Some("acp-parent".into()),
        method: "tool_call".into(),
        params: json!({"sessionUpdate":"tool_call","toolCallId":"review","name":"invoke_subagent",
            "status":"completed","rawInput":{"TypeName":"research","Role":"Review retry handling",
            "Prompt":"Find the retry limit and check which errors are retried."},
            "rawOutput":{"output":"The client retries transient failures up to three times."}}),
    }));
    review_skill(
        l,
        "review",
        "Review a change for correctness and regressions",
    );
}

pub(super) fn skills(state: &mut Workspace, scene: &str) {
    super::scene(state, scene);
    let l = crate::live::live_mut(state);
    review_skill(l, "Code Review", "Check a change for regressions");
}

fn review_skill(l: &mut crate::live::Live, name: &str, description: &str) {
    let scope = l.app.sessions[0].scope.clone();
    l.app.skills.insert(
        scope,
        Ok(vec![caelum_core::opencode::Skill {
            id: "review".into(),
            name: name.into(),
            description: description.into(),
        }]),
    );
    l.sync_editors();
    l.drafts[0].replace_text("Use $rev");
    l.drafts[0].set_caret("Use $rev".len());
    l.drafts[0].focused = true;
}

pub(super) fn codex(state: &mut Workspace) {
    let l = crate::live::live_mut(state);
    let session = &mut l.app.sessions[0];
    session.options.model = Some("gpt-6.3-astra".into());
    session.options.effort = Some("high".into());
    let efforts = ["low", "medium", "high", "xhigh"].map(|id| json!({"id":id,"name":id}));
    l.app.choices.insert(session.scope.clone(), serde_json::from_value(json!({
        "models": [
            {"id":"gpt-6.3-astra","name":"GPT-6.3 Astra","efforts":efforts,
             "serviceTiers":[{"id":"priority","name":"Fast","description":"2x speed, increased usage"}]},
            {"id":"gpt-5.4-mini","name":"GPT-5.4 Mini","efforts":[]}
        ],
        "agents":[], "defaultModel":"gpt-6.3-astra"
    })).unwrap());
}

pub(super) fn agent_defaults(l: &mut crate::live::Live) {
    l.app
        .set_installed_providers(vec![Provider::OpenCode, Provider::Antigravity]);
    l.app.preferences.default_provider = Provider::OpenCode;
    l.panels.settings_provider = Provider::OpenCode;
    let mut scope = l.app.sessions[0].scope.clone();
    scope.provider = Provider::OpenCode;
    l.app.edit_provider_options(&scope, |options| {
        options.model = Some("openai/gpt-6-luna".into());
        options.effort = Some("xhigh".into());
        options.agent = Some("build".into());
    });
    let efforts = ["low", "medium", "high", "xhigh", "max"].map(|id| json!({"id":id,"name":id}));
    let subagents = [
        ("General", "deepseek/flash", "max"),
        ("Explore", "deepseek/flash", "max"),
        ("Orchestrator", "openai/gpt-6.3-astra", "xhigh"),
    ].map(|(name, model, effort)| {
        json!({"id":name.to_lowercase(), "name":name, "model":model, "effort":effort})
    });
    l.app.choices.insert(
        scope,
        serde_json::from_value(json!({
            "models": [
                {"id":"openai/gpt-6-luna", "name":"GPT-6 Luna", "efforts":efforts},
                {"id":"deepseek/flash", "name":"DeepSeek V4.1 Flash 1017", "efforts":efforts},
                {"id":"openai/gpt-6.3-astra", "name":"GPT-6.3 Astra", "efforts":efforts}
            ],
            "agents": [{"id":"build", "name":"Build"}, {"id":"plan", "name":"Plan"}],
            "subagents": subagents,
            "defaultModel": "openai/gpt-6-luna"
        }))
        .unwrap(),
    );
}

pub(super) fn vercel(state: &mut Workspace) {
    super::scene(state, "vercel");
    scene(state, "models");
}

pub(super) fn scene(state: &mut Workspace, name: &str) {
    let l = state.live.as_mut().unwrap();
    let efforts = ["low", "medium", "high", "xhigh", "max"].map(|id| json!({"id":id,"name":id}));
    let codex = l.app.sessions[0].scope.clone();
    l.app.choices.insert(codex, serde_json::from_value(json!({
        "models":[{"id":"gpt-5.3-codex","name":"GPT-5.3 Codex","efforts":efforts,"defaultEffort":"medium"}],
        "agents":[{"id":"default","name":"Default"}],"defaultModel":"gpt-5.3-codex"
    })).unwrap());
    l.app
        .preferences
        .favorite_models
        .insert("codex".into(), vec!["gpt-5.3-codex".into()]);
    l.app.sessions[0].scope.provider = Provider::OpenCode;
    l.app.sessions[0].options.model = Some("openai/gpt-5.4".into());
    l.app.sessions[0].options.effort = Some("high".into());
    l.app.sessions[0].options.agent = Some("build".into());
    let scope = l.app.sessions[0].scope.clone();

    let mut models = Vec::new();
    for (id, name, context) in [
        ("gpt-5.4", "GPT-5.4", 1_050_000),
        ("gpt-5.4-mini", "GPT-5.4 Mini", 400_000),
        ("gpt-5.4-nano", "GPT-5.4 Nano", 400_000),
        ("gpt-5.3-codex", "GPT-5.3 Codex", 400_000),
        ("gpt-5.2", "GPT-5.2", 400_000),
        ("gpt-5.2-codex", "GPT-5.2 Codex", 400_000),
        ("gpt-5.1", "GPT-5.1", 400_000),
        ("gpt-5.1-codex", "GPT-5.1 Codex", 400_000),
        ("gpt-5-mini", "GPT-5 Mini", 400_000),
        ("gpt-5-nano", "GPT-5 Nano", 400_000),
        ("gpt-4.1", "GPT-4.1", 1_000_000),
        ("o3", "o3", 200_000),
        ("o4-mini", "o4 Mini", 200_000),
    ] {
        models.push(json!({"id":format!("openai/{id}"),"name":name,"provider":{"id":"openai","name":"OpenAI"},"contextWindow":context,"efforts":efforts,"defaultEffort":"medium"}));
    }
    for (id, name, context) in [
        ("kimi-k2.5", "Kimi K2.5", 262_144),
        ("kimi-k2-thinking", "Kimi K2 Thinking", 262_144),
        ("kimi-k2", "Kimi K2", 131_072),
        ("minimax-m2.5", "MiniMax M2.5", 204_800),
        ("minimax-m2.1", "MiniMax M2.1", 204_800),
        ("minimax-m2", "MiniMax M2", 204_800),
        ("glm-5", "GLM-5", 204_800),
        ("glm-4.7", "GLM-4.7", 204_800),
        ("glm-4.6", "GLM-4.6", 204_800),
    ] {
        models.push(json!({"id":format!("opencode-go/{id}"),"name":name,"provider":{"id":"opencode-go","name":"OpenCode Go"},"contextWindow":context,"efforts":[]}));
    }
    for (id, name, context) in [
        ("claude-sonnet-4-6", "Claude Sonnet 4.6", 200_000),
        ("deepseek-v3.2", "DeepSeek V3.2", 128_000),
        ("gemini-3-pro", "Gemini 3 Pro", 1_000_000),
        ("grok-4", "Grok 4", 256_000),
        ("llama-4-maverick", "Llama 4 Maverick", 1_000_000),
        ("mistral-large-3", "Mistral Large 3", 256_000),
        ("qwen3-coder", "Qwen3 Coder", 262_144),
        ("big-pickle", "Big Pickle", 200_000),
    ] {
        models.push(json!({"id":format!("opencode/{id}"),"name":name,"provider":{"id":"opencode","name":"OpenCode Zen"},"contextWindow":context,"efforts":[]}));
    }
    l.app.choices.insert(
        scope.clone(),
        serde_json::from_value(
            json!({"models":models,"agents":[{"id":"build","name":"Build"},{"id":"plan","name":"Plan"}],"defaultModel":"openai/gpt-5.4"}),
        )
        .unwrap(),
    );
    l.app.preferences.favorite_models.insert(
        scope.provider.as_str().into(),
        vec![
            "opencode/gemini-3-pro".into(),
            "openai/gpt-5.4".into(),
            "opencode-go/kimi-k2.5".into(),
            "opencode/mistral-large-3".into(),
        ],
    );
    if name == "models-settings" {
        l.panels.settings_page = settings::Page::Providers;
        l.panels.settings_provider = Provider::OpenCode;
        panels::show(state, panels::Screen::Settings);
    }
    crate::models::open(
        state,
        (name == "models-settings").then_some(Provider::OpenCode),
    );
    if name == "models-empty" {
        state
            .live
            .as_mut()
            .unwrap()
            .models
            .query
            .replace_text("no matching models");
    }
}
