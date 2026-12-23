pub(super) fn apply_stats(l: &mut crate::live::Live, project: &str, name: &str) {
    use serde_json::json;
    let tokens = json!({"input":420000,"output":120000,"reasoning":80000,"cache":{"read":920000,"write":12000}});
    l.app.services.checkouts.get_mut(project).unwrap().stats = Some(serde_json::from_value(json!({
        "range":{"from":0,"to":1800000000000_u64},"sessions":24,"subagents":8,"prompts":126,"steps":393,
        "tokens":tokens,
        "cost":14.28,"durationMs":7382000,"activeDays":25,"streak":4,
        "activity":(1..=30).map(|i| json!({"date":format!("2026-10-{i:02}"),"steps":if i%6==2 {0} else {(i*17)%27+2}})).collect::<Vec<_>>(),
        "models":[{"model":{"providerID":"openai","id":"gpt-5.3-codex"},"steps":242,"cost":10.14,
            "tokens":{"input":270000,"output":90000,"reasoning":60000,"cache":{"read":650000,"write":8000}}},
            {"model":{"providerID":"anthropic","id":"claude-sonnet-4-6"},"steps":151,"cost":4.14,
            "tokens":{"input":150000,"output":30000,"reasoning":20000,"cache":{"read":270000,"write":4000}}}]
    })).unwrap());
    let checkout = l.app.services.checkouts.get_mut(project).unwrap();
    checkout.stats_filter =
        serde_json::to_string(&caelum_protocol::OpenCodeStatsFilter::default()).unwrap();
    checkout.stats_projects = vec![
        caelum_protocol::OpenCodeStatsProject {
            id: project.into(),
            name: Some("Caelum".into()),
            canonical: project.into(),
        },
        caelum_protocol::OpenCodeStatsProject {
            id: "/projects/website".into(),
            name: Some("Website".into()),
            canonical: "/projects/website".into(),
        },
    ];
    if name == "stats-empty" {
        *checkout.stats.as_mut().unwrap() = caelum_protocol::OpenCodeStats::default();
    }
}

pub(super) fn apply_usage(
    app: &mut caelum_core::application::Workspace,
    project: &str,
    name: &str,
) {
    use caelum_core::application::{Provider, Task};
    if name == "usage" {
        app.sessions[0].scope.provider = Provider::OpenCode;
        app.services
            .checkouts
            .get_mut(project)
            .unwrap()
            .usage
            .insert(
                Provider::OpenCode,
                serde_json::json!({
                    "workspace": {"name": "Personal workspace"},
                    "go": {
                        "rolling": {"percent": 24},
                        "weekly": {"percent": 82},
                        "monthly": {"percent": 12}
                    }
                }),
            );
    } else if name == "usage-loading" {
        app.sessions[0].scope.provider = Provider::OpenCode;
        app.task(Task::Usage {
            project: project.into(),
            provider: Provider::OpenCode,
        });
    }
}
