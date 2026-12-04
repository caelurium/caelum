use super::*;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

fn diagram_count(rt: &Runtime<Workspace>) -> usize {
    rt.elements()
        .iter()
        .filter(|e| !e.exiting && e.role == "img" && e.label.as_deref() == Some("Mermaid diagram"))
        .count()
}

fn wait_for_diagrams(rt: &mut Runtime<Workspace>, done: &mpsc::Receiver<()>, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        advance(rt, 0.1);
        if diagram_count(rt) == count {
            return;
        }
        done.recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("background diagram worker should wake the transcript");
    }
}

fn press(rt: &mut Runtime<Workspace>, label: &str) {
    let e = rt
        .elements()
        .into_iter()
        .find(|e| !e.exiting && e.label.as_deref() == Some(label) && e.visible[3] > 0.0)
        .unwrap_or_else(|| panic!("missing {label}"));
    let [x, y, w, h] = e.visible;
    assert!(w > 0. && h > 0., "hidden {label}");
    let (x, y) = (x + w * 0.5, y + h * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    advance(rt, 0.12);
}

#[test]
fn transcript_diagram_can_show_source_copy_either_form_and_zoom() {
    use caelum_core::application::Provider;
    let mut rt = live_runtime();
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    let (send, done) = mpsc::channel();
    let source = "flowchart LR\n  A[Draft] --> B[Ready]";
    rt.update(|s, _| {
        let live = s.live.as_mut().unwrap();
        live.diagrams = crate::diagrams::State::new(Arc::new(move || {
            let _ = send.send(());
        }));
        let conversation = &mut live.app.sessions[0].conversation;
        conversation.history(
            Provider::OpenCode,
            &[serde_json::json!({
                "id": "diagram-answer", "type": "assistant",
                "content": [{"type":"text", "text": format!("## Delivery\n\n```mermaid\n{source}")}]
            })],
            false,
        );
        conversation.set_working(true);
    });
    advance(&mut rt, 0.1);
    assert_eq!(diagram_count(&rt), 0);
    let append = |s: &mut Workspace, suffix: &str| {
        let entry = crate::live::live_mut(s).app.sessions[0]
            .conversation
            .entries
            .last_mut()
            .unwrap();
        entry.text.push_str(suffix);
    };
    rt.update(|s, _| append(s, "\n```\n"));
    wait_for_diagrams(&mut rt, &done, 1);
    rt.update(|s, _| append(s, "\nNext step."));
    rt.frame(1.0 / 60.0);
    assert_eq!(
        diagram_count(&rt),
        1,
        "appending prose must not hide a settled diagram"
    );
    press(&mut rt, "Copy diagram source");
    assert_eq!(
        clipboard.text().as_deref().map(String::as_str),
        Some(source)
    );
    press(&mut rt, "Copy diagram image");
    assert!(clipboard.content().unwrap().image().is_some());
    press(&mut rt, "Show diagram source");
    assert_eq!(diagram_count(&rt), 0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| { !e.exiting && e.text.as_deref().is_some_and(|t| t.contains("A[Draft]")) })
    );
    press(&mut rt, "Show rendered diagram");
    assert_eq!(diagram_count(&rt), 1);
    press(&mut rt, "Inspect Mermaid diagram");
    advance(&mut rt, 0.5);
    assert_eq!(
        crate::live::live(&rt.state).panels.overlay(),
        Some(crate::panels::Screen::Diagram)
    );
    assert!(rt.find("image-canvas").is_some());
    let canvas_image = |rt: &Runtime<Workspace>| {
        rt.elements()
            .into_iter()
            .find(|e| !e.exiting && e.role == "img" && e.path.contains("image-canvas"))
            .unwrap()
            .rect
    };
    let fitted = canvas_image(&rt)[2];
    press(&mut rt, "Zoom in");
    assert!(canvas_image(&rt)[2] > fitted + 1.0);
    let [x, y, w, h] = element(&rt, "image-canvas").visible;
    for _ in 0..5 {
        if canvas_image(&rt)[2] > w + 160.0 {
            break;
        }
        press(&mut rt, "Zoom in");
    }
    let start = canvas_image(&rt)[0];
    assert!(
        start >= x - 1.0,
        "the left edge must be reachable at zero scroll"
    );
    let (x, y) = (x + w * 0.6, y + h * 0.5);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_move(x - 80.0, y);
    rt.frame(1.0 / 60.0);
    rt.pointer_up(x - 80.0, y);
    advance(&mut rt, 0.2);
    assert!(
        canvas_image(&rt)[0] < start - 20.0,
        "drag must pan the zoomed diagram (image {:?}, start {start}; canvas {w}×{h})",
        canvas_image(&rt)
    );
    rt.update(|_, tx| tx.focus("image-canvas", true));
    let dragged = canvas_image(&rt)[0];
    key(&mut rt, Key::Left, Mods::default());
    advance(&mut rt, 0.2);
    assert!(canvas_image(&rt)[0] > dragged + 10.0);
    press(&mut rt, "Fit");
    advance(&mut rt, 0.5);
    assert!(
        (canvas_image(&rt)[2] - fitted).abs() < 1.0,
        "Fit should restore the original scale: {fitted} vs {}",
        canvas_image(&rt)[2]
    );
    key(&mut rt, Key::Escape, Mods::default());
    assert!(crate::live::live(&rt.state).panels.overlay().is_none());
    assert_eq!(diagram_count(&rt), 1);
    rt.update(|s, _| {
        append(
            s,
            &format!("\n\n```diff\n-a\n+b\n```\n\n```text\ntext\n```\n\n```mermaid\n{source}\n```"),
        )
    });
    wait_for_diagrams(&mut rt, &done, 2);
    press(&mut rt, "Show diagram source");
    assert_eq!(
        diagram_count(&rt),
        1,
        "identical fences have independent controls"
    );
}
