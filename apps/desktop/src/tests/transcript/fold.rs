use super::*;
use crate::live::live;

fn visible_text(rt: &Runtime<Workspace>, text: &str) -> bool {
    rt.elements().iter().any(|element| {
        !element.exiting
            && element.visible[2] > 0.0
            && element.visible[3] > 0.0
            && element
                .text
                .as_deref()
                .is_some_and(|value| value.contains(text))
    })
}

fn fold_button(rt: &Runtime<Workspace>) -> ElementInfo {
    rt.elements()
        .into_iter()
        .find(|element| {
            !element.exiting
                && element.role == "button"
                && element
                    .label
                    .as_deref()
                    .is_some_and(|label| label.starts_with("Worked for"))
        })
        .expect("folded work disclosure")
}

#[test]
fn completed_work_collapses_and_toggles_in_both_directions() {
    let mut rt = design_runtime("work-fold", (1280.0, 1000.0));
    let button = fold_button(&rt);
    assert_eq!(button.label.as_deref(), Some("Worked for 1m 13s"));
    assert_eq!(button.expanded, Some(false));
    let key = button.key.clone().unwrap();
    let before = button.rect[1];
    assert!(rt.find("tool-0-opencode-tool-read").is_none());
    assert!(rt.find("tool-0-opencode-tool-run").is_none());
    assert!(rt.find("tool-0-opencode-tool-patch").is_none());

    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).expanded, Some(true));
    assert!(
        (element(&rt, &key).rect[1] - before).abs() < 2.0,
        "expanding keeps the disclosure in place"
    );
    for tool in ["read", "run", "patch"] {
        assert!(
            rt.find(&format!("tool-0-opencode-tool-{tool}")).is_some(),
            "{tool} should be revealed"
        );
    }

    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).expanded, Some(false));
    assert!(rt.find("tool-0-opencode-tool-read").is_none());
    assert!(rt.find("tool-0-opencode-tool-run").is_none());
    assert!(rt.find("tool-0-opencode-tool-patch").is_none());
    assert_eq!(fold_button(&rt).key.as_deref(), Some(key.as_str()));
}

#[test]
fn opening_a_step_keeps_the_disclosure_and_collapsing_it_hides_details() {
    let mut rt = design_runtime("work-fold", (1280.0, 1000.0));
    let key = fold_button(&rt).key.unwrap();
    click(&mut rt, &key);
    advance(&mut rt, 0.4);
    click(&mut rt, "tool-0-opencode-tool-read");
    assert_eq!(
        element(&rt, "tool-0-opencode-tool-read").expanded,
        Some(true)
    );
    assert_eq!(element(&rt, &key).expanded, Some(true));

    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).expanded, Some(false));
    assert!(rt.find("tool-0-opencode-tool-read").is_none());
    assert!(
        !rt.state
            .live
            .as_ref()
            .unwrap()
            .expanded
            .contains(&(0, "opencode-tool-read".into()))
    );
}

#[test]
fn pre_expanded_work_can_collapse_without_losing_its_disclosure() {
    let mut rt = design_runtime("work-fold-expanded", (1280.0, 1000.0));
    let key = fold_button(&rt).key.unwrap();
    assert_eq!(element(&rt, &key).expanded, Some(true));
    assert!(rt.find("tool-0-opencode-tool-run").is_some());

    click(&mut rt, &key);
    assert_eq!(element(&rt, &key).expanded, Some(false));
    assert!(rt.find("tool-0-opencode-tool-run").is_none());
}

#[test]
fn active_work_and_failures_stay_visible() {
    let live = design_runtime("work-fold-live", (1280.0, 1000.0));
    assert!(
        live.elements().iter().all(|element| {
            element
                .label
                .as_deref()
                .is_none_or(|label| !label.starts_with("Worked for"))
        }),
        "an unfinished turn must not collapse"
    );
    for tool in ["read", "run", "patch", "verify"] {
        assert!(
            live.find(&format!("tool-0-opencode-tool-{tool}")).is_some(),
            "{tool} should stay visible"
        );
    }

    let failed = design_runtime("work-fold-failed", (1280.0, 1000.0));
    assert_eq!(
        fold_button(&failed).label.as_deref(),
        Some("Worked for 59.0s")
    );
    assert!(failed.find("tool-0-opencode-tool-failed").is_some());
    assert!(
        failed.elements().iter().any(|element| {
            !element.exiting
                && element.text.as_deref()
                    == Some("The retry test failed before the timer was re-armed.")
        }),
        "the failed tool error must stay expanded"
    );
    assert!(
        failed
            .elements()
            .iter()
            .any(|element| { !element.exiting && element.text.as_deref() == Some("Exit 101") })
    );
}

fn assert_exit_only_failure(rt: &Runtime<Workspace>) {
    let entry = &live(&rt.state).app.sessions[0].conversation.entries;
    let run = entry
        .iter()
        .find(|entry| entry.id == "opencode-tool-run")
        .unwrap();
    assert_eq!(run.status(), "completed");
    assert!(run.error.is_empty());
    assert_eq!(run.metadata["exit"].as_i64(), Some(1));
    assert_eq!(
        element(rt, "tool-0-opencode-tool-run")
            .description
            .as_deref(),
        Some("Failed")
    );
    assert!(visible_text(rt, "Exit 1"));
    assert!(!visible_text(rt, "17 passed; 1 failed"));
}

#[test]
fn exit_only_completed_tools_show_failure_details_and_output_in_both_modes() {
    let mut normal = design_runtime("work-fold-exit", (1280.0, 1000.0));
    assert_exit_only_failure(&normal);
    for tool in ["read", "run", "patch"] {
        assert!(
            normal
                .find(&format!("tool-0-opencode-tool-{tool}"))
                .is_some()
        );
    }
    click(&mut normal, "tool-0-opencode-tool-run");
    advance(&mut normal, 0.4);
    assert_eq!(
        element(&normal, "tool-0-opencode-tool-run").expanded,
        Some(true)
    );
    assert!(visible_text(&normal, "17 passed; 1 failed"));

    let mut peaceful = design_runtime("work-fold-exit", (1280.0, 1000.0));
    click(&mut peaceful, "peaceful-mode-toggle");
    advance(&mut peaceful, 0.4);
    assert!(live(&peaceful.state).app.preferences.peaceful_mode);
    assert!(peaceful.find("tool-0-opencode-tool-read").is_none());
    assert!(peaceful.find("tool-0-opencode-tool-patch").is_none());
    assert_exit_only_failure(&peaceful);
    click(&mut peaceful, "tool-0-opencode-tool-run");
    advance(&mut peaceful, 0.4);
    assert_eq!(
        element(&peaceful, "tool-0-opencode-tool-run").expanded,
        Some(true)
    );
    assert!(visible_text(&peaceful, "17 passed; 1 failed"));
}
