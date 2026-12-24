use crate::{Workspace, evaluation, live, on_key, state, theme, window};
use rune::{AppSpec, Cx, El};

fn view(s: &Workspace, cx: &mut Cx<Workspace>) -> El {
    let preferences = s.live.as_ref().map(|l| &l.app.preferences);
    let dark = match preferences.map(|p| p.theme.as_str()) {
        Some("dark") => true,
        Some("light") => false,
        _ => cx.system_dark(),
    };
    // Settings replaces the workspace root, so its contents ride the root's fade.
    let reduced = cx.is_reduced_motion();
    theme::window(preferences, dark, |k, glass| {
        crate::ui::workspace::mode(window(s, cx, k, glass), reduced)
    })
}

pub(super) fn spec() -> AppSpec<Workspace> {
    AppSpec {
        min_size: Some((800.0, 620.0)),

        fonts: &[
            include_bytes!("../assets/fonts/Inter.ttf"),
            include_bytes!("../assets/fonts/OpenMono-Regular.ttf"),
            include_bytes!("../assets/fonts/OpenMono-Bold.ttf"),
        ],
        families: crate::theme::families(),
        poll: Some(state::poll),
        setup: Some(live::setup),
        on_key: Some(on_key),
        scenes: evaluation::SCENES,
        ..AppSpec::new("Caelum", (1280.0, 1000.0), Workspace::new, view)
    }
}
