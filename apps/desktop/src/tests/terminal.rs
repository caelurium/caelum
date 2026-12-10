use super::*;

#[test]
fn terminal_preview_reads_the_prompt_and_keeps_each_transcript() {
    let mut rt = design_runtime("terminal", (1280.0, 1000.0));
    let screen = element(&rt, "terminal-screen");
    assert!(screen.focusable);
    assert!(screen.rect[2] > 0.0 && screen.rect[3] > 0.0);
    assert!(screen.label.as_deref() == Some("Terminal output"));
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("git status")
    );
    assert!(
        element(&rt, "terminal-line-1")
            .text
            .as_deref()
            .unwrap()
            .contains("On branch main")
    );

    click(&mut rt, "terminal-tab-1");
    advance(&mut rt, 0.2);
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("cargo test")
    );

    click(&mut rt, "nav-files");
    advance(&mut rt, 0.2);
    click(&mut rt, "nav-terminal");
    advance(&mut rt, 0.2);
    assert!(
        element(&rt, "terminal-line-0")
            .text
            .as_deref()
            .unwrap()
            .contains("cargo test")
    );
    let live = rt.state.live.as_ref().unwrap();
    assert_eq!(live.panels.inspector, crate::panels::Screen::Terminal);
}
