//! Caelum's shared visual vocabulary, used by live views and deterministic previews.
mod composer;
pub(crate) mod markdown;
pub(crate) mod navigation;
pub(crate) mod picker;
mod prompt;
pub(crate) mod slider;
pub(crate) mod tabs;
pub(crate) mod titlebar;
pub(crate) mod workspace;

pub(crate) use composer::{
    composer, composer_card, composer_disclosure, composer_dock, composer_editor, composer_list,
    composer_surface,
};
pub(crate) use prompt::prompt;
use rune::{El, Icon, TextStyle, col, icon, row, text};
use rune_kit::{Kit, shell::SidebarRow};

// The stepped C from the wordmark on a four-cell grid.
pub(crate) const MATRIX: Icon = Icon {
    name: "caelum-matrix",
    view: 15.0,
    body: r#"<path fill="currentColor" d="M4 0h3v3H4zM8 0h3v3H8zM12 0h3v3h-3zM0 4h3v3H0zM0 8h3v3H0zM4 12h3v3H4zM8 12h3v3H8zM12 12h3v3h-3z"/>"#,
};

pub fn shortcut(label: &str) -> std::borrow::Cow<'_, str> {
    if cfg!(target_os = "macos") || !label.contains('⌘') {
        label.into()
    } else {
        label.replace('⇧', "Shift+").replace('⌘', "Ctrl+").into()
    }
}

pub fn tonal_fill(k: &Kit) -> rune::Color {
    k.alpha(k.c.text_base, if k.dark { 0.08 } else { 0.06 })
}

/// App-sized controls, including the same keyboard and disabled treatment everywhere.
pub struct Button(rune_kit::Button, rune_kit::ButtonVariant);
impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self(
            rune_kit::Button::new(label).control_size(rune_kit::ControlSize::Large),
            rune_kit::ButtonVariant::Neutral,
        )
    }
    pub fn variant(mut self, value: rune_kit::ButtonVariant) -> Self {
        self.0 = self.0.variant(value);
        self.1 = value;
        self
    }
    pub fn disabled(mut self, value: bool) -> Self {
        self.0 = self.0.disabled(value);
        self
    }
    pub fn skin_with(
        mut self,
        f: impl FnOnce(rune_kit::ButtonSkin) -> rune_kit::ButtonSkin + 'static,
    ) -> Self {
        self.0 = self.0.skin_with(f);
        self
    }
    pub fn icon(mut self, value: &'static Icon) -> Self {
        self.0 = self.0.icon(value);
        self
    }
    pub fn on_press<S: 'static>(mut self, f: impl Fn(&mut S) + 'static) -> Self {
        self.0 = self.0.on_press(f);
        self
    }
    pub fn on_press_tx<S: 'static>(mut self, f: impl Fn(&mut S, &mut rune::Tx) + 'static) -> Self {
        self.0 = self.0.on_press(f);
        self
    }
    pub fn build(self, k: &Kit) -> El {
        use rune_kit::ButtonVariant as V;
        let mut skin = k.clone();
        skin.ty.ui = TextStyle::new(12.0, 450.0);
        skin.ty.ui_medium = TextStyle::new(12.0, 550.0);
        skin.elevation.button_neutral.clear();
        skin.elevation.button_contrast.clear();
        skin.c.bg_button_neutral = match self.1 {
            V::Danger => k.alpha(k.c.danger.fg, 0.10),
            V::Warning => k.alpha(k.c.warning.fg, 0.10),
            _ => tonal_fill(k),
        };
        skin.c.bg_contrast = k.c.bg_accent;
        skin.c.text_contrast = k.c.submit_fg;
        let border = match self.1 {
            V::Danger => k.alpha(k.c.danger.fg, 0.22),
            V::Warning => k.alpha(k.c.warning.fg, 0.22),
            _ => rune::Color::TRANSPARENT,
        };
        let element = self
            .0
            .build(&skin)
            .h(32.0)
            .px(12.0)
            .radius(8.0)
            .border(1.0, border)
            .focus_ring(1.5, 1.0, k.c.border_focus)
            .self_start();
        if self.1 == V::Contrast {
            element.gradient(rune::Color::TRANSPARENT, rune::Color::TRANSPARENT)
        } else {
            element
        }
    }
}

pub fn field(editor: &rune::TextEdit, label: &str, placeholder: &str, k: &Kit) -> El {
    rune::text_input(editor, k.ty.ui)
        .single_line()
        .label(label)
        .placeholder(placeholder, k.c.text_muted)
        .color(k.c.text_base)
        .selection_color(k.selection())
        .w_full()
        .min_h(34.0)
        .px(10.0)
        .py(6.0)
        .radius(7.0)
        .fill(k.c.bg_base)
        .border(
            1.0,
            if editor.focused {
                k.c.border_focus
            } else {
                k.c.border_base
            },
        )
}

pub fn card(k: &Kit) -> El {
    col()
        .w_full()
        .gap(12.0)
        .padding(14.0)
        .radius(10.0)
        .fill(k.c.layer_01)
        .border(1.0, k.c.border_base)
}

pub fn divider(k: &Kit) -> El {
    rune::el().w_full().h(1.0).fill(k.c.border_weak)
}

pub const POPUP_RADIUS: f32 = 10.0;
pub const POPUP_OFFSET: f32 = 6.0;

/// The one titlebar band across the window: tabs, history and session controls.
pub const TITLEBAR_HEIGHT: f32 = 44.0;

pub fn popup_scrim<S: 'static>(
    key: impl Into<String>,
    close: impl Fn(&mut S) + Clone + 'static,
) -> El {
    let secondary = close.clone();
    rune::el()
        .key(key.into())
        .role("none")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .on_press(close)
        .on_secondary_press(move |s: &mut S, _, _| secondary(s))
}

pub fn popup_header(
    title: impl Into<String>,
    subtitle: Option<&str>,
    trailing: Option<El>,
    k: &Kit,
) -> El {
    let heading = col()
        .min_w(0.0)
        .grow(1.0)
        .gap(2.0)
        .child(
            text(title.into())
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate(),
        )
        .children(
            subtitle
                .filter(|s| !s.is_empty())
                .map(|detail| text(detail).font(k.ty.small).color(k.c.text_muted).wrap()),
        );
    col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .px(8.0)
                .pt(5.0)
                .pb(2.0)
                .gap(8.0)
                .center_y()
                .child(heading)
                .children(trailing),
        )
        .child(divider(k))
}

pub fn popup<S: 'static>(
    key: &str,
    anchor: &str,
    content: El,
    placement: rune_kit::Placement,
    close: impl Fn(&mut S) + Clone + 'static,
    k: &Kit,
    layers: &mut Vec<El>,
) {
    layers.push(popup_scrim(format!("{key}-scrim"), close.clone()));
    let content = content
        .key(key)
        .padding(6.0)
        .modal(true, close)
        .focus_return(anchor);
    layers.push(
        rune_kit::popover::anchored(
            k,
            rune_kit::popover::raised(k, content, POPUP_RADIUS),
            anchor,
            placement,
            POPUP_OFFSET,
        )
        .transition(rune::Transition::scale(0.985).combined(rune::Transition::opacity()))
        .transition_motion(
            rune::Curve::tween(0.12, rune::Easing::EASE_OUT),
            rune::Curve::tween(0.09, rune::Easing::EASE_IN),
        ),
    );
}

pub fn choice(title: &str, detail: &str, selected: bool, k: &Kit) -> El {
    k.interactive(
        row()
            .w_full()
            .min_h(44.0)
            .px(10.0)
            .py(7.0)
            .gap(10.0)
            .center_y()
            .radius(6.0)
            .fill(if selected {
                k.c.hover
            } else {
                rune::Color::TRANSPARENT
            })
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(
                        text(title)
                            .font(crate::theme::row_title(k))
                            .color(k.c.text_base)
                            .help_when_truncated(title)
                            .truncate(),
                    )
                    .children(
                        (!detail.is_empty())
                            .then(|| caption(detail, k).truncate().help_when_truncated(detail)),
                    ),
            )
            .child(
                icon(k.glyph.check_small, 13.0)
                    .color(k.c.text_accent)
                    .opacity(if selected { 1.0 } else { 0.0 }),
            ),
    )
    .role("button")
    .label(title)
    .description(if detail.is_empty() { title } else { detail })
    .focusable(true)
    .focus_ring(1.5, 0.0, k.c.border_focus)
}

pub fn tab(title: &str, selected: bool, k: &Kit) -> El {
    segment(title, selected, k).h(30.0)
}

pub fn segmented_track() -> El {
    row()
        .gap(2.0)
        .py(3.0)
        .center_y()
        .role("tablist")
        .focus_group()
}

pub fn segment(title: &str, selected: bool, k: &Kit) -> El {
    inline_choice(title, selected, k.ty.ui, k)
}

pub fn inline_choice(title: &str, selected: bool, font: TextStyle, k: &Kit) -> El {
    let active = TextStyle {
        weight: 550.0,
        ..font
    };
    // Reserve the selected width so switching choices never shifts the next hit target.
    let width = rune::text::measure(title, &[], active, None).0.ceil();
    k.interactive(
        row()
            .h(26.0)
            .px(8.0)
            .radius(6.0)
            .center()
            .fill(if selected {
                tonal_fill(k)
            } else {
                rune::Color::TRANSPARENT
            })
            .hover_group()
            .child(
                text(title)
                    .w(width)
                    .shrink()
                    .font(if selected { active } else { font })
                    .color(if selected {
                        k.c.text_base
                    } else {
                        k.c.text_muted
                    })
                    .group_color(k.c.text_base)
                    .truncate(),
            ),
    )
    .role("tab")
    .label(title)
    .hover_motion(k.motion.control, k.motion.control)
    .focusable(true)
    .focus_selected(selected)
    .focus_ring(1.5, -1.5, k.c.border_focus)
}

pub fn notice(title: &str, detail: &str, k: &Kit) -> El {
    card(k)
        .gap(4.0)
        .child(text(title).font(k.ty.ui_medium).color(k.c.danger.fg))
        .child(caption(detail, k).selectable(true))
}

pub fn skeleton(label: &str, lines: usize, k: &Kit) -> El {
    let mut body = col()
        .w_full()
        .gap(12.0)
        .py(12.0)
        .role("status")
        .label(label);
    for i in 0..lines {
        body = body.child(
            row()
                .w_full()
                .gap(12.0)
                .child(rune::el().size(18.0, 18.0).radius(5.0).fill(k.c.layer_03))
                .child(
                    col()
                        .grow(1.0)
                        .gap(7.0)
                        .child(
                            rune::el()
                                .w_full()
                                .max_w(if i % 2 == 0 { 260.0 } else { 190.0 })
                                .h(9.0)
                                .radius(4.0)
                                .fill(k.c.layer_03),
                        )
                        .child(
                            rune::el()
                                .w_full()
                                .max_w(130.0)
                                .h(7.0)
                                .radius(3.0)
                                .fill(k.c.layer_03),
                        ),
                ),
        );
    }
    body
}

/// A moving highlight over stationary ink. The two slides share a clock and cancel
/// each other's translation; Rune holds them still under reduced motion.
fn shimmer(base: El, highlight: El, width: f32, height: f32) -> El {
    let band = (width * 0.45).clamp(10.0, 42.0);
    let slide =
        |from, to| rune::LoopSpec::slide(2.2, [from, 0.0], [to, 0.0]).easing(rune::Easing::LINEAR);
    row()
        .w(width)
        .h(height)
        .clip_rounded(0.0)
        .child(base)
        .child(
            rune::el()
                .key("shimmer-band")
                .absolute(0.0, 0.0)
                .size(band, height)
                .a11y_hidden()
                .clip_fade(band / 2.0, 0.0, band / 2.0, 0.0)
                .looping(slide(-1.0, width / band))
                .child(
                    rune::el()
                        .key("shimmer-ink")
                        .absolute(0.0, 0.0)
                        .size(band, height)
                        .looping(slide(1.0, -width / band))
                        .child(highlight.absolute(0.0, 0.0)),
                ),
        )
}

pub fn busy_text(value: &str, font: TextStyle, k: &Kit) -> El {
    let (width, height) = rune::text::measure(value, &[], font, None);
    shimmer(
        text(value).font(font).color(k.c.text_muted),
        text(value).font(font).color(k.c.text_base),
        width.ceil(),
        height.ceil(),
    )
    .label(value)
}

pub fn busy_icon(glyph: &'static Icon, size: f32, k: &Kit) -> El {
    shimmer(
        icon(glyph, size).color(k.c.icon_muted),
        icon(glyph, size).color(k.c.icon_base),
        size,
        size,
    )
    .label("Running")
    .key("status-running")
}

pub(crate) fn status_dot(ink: rune::Color) -> El {
    rune::el().size(6., 6.).radius(3.).fill(ink).a11y_hidden()
}

/// Keep the whole row clickable. Only the glyph or label with `group_color`
/// responds to the pointer; keyboard focus still outlines the full target.
pub(crate) fn inline_action(element: El, k: &Kit) -> El {
    element
        .role("button")
        .hover_group()
        .hover_motion(k.motion.control, k.motion.control)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .focus_ring(1.5, 0., k.c.border_focus)
}

pub fn disclosure(open: bool, k: &Kit) -> El {
    icon(&rune_kit::glyphs::CHEVRON_DOWN, 12.0)
        .color(k.c.icon_muted)
        .group_color(k.c.icon_base)
        .rotate(if open {
            0.0
        } else {
            -std::f32::consts::FRAC_PI_2
        })
        .rotate_motion(k.motion.disclosure)
        .a11y_hidden()
}

pub fn outcome(value: caelum_core::application::presentation::Outcome, k: &Kit) -> El {
    use caelum_core::application::presentation::Outcome;
    static CHECK: Icon = Icon {
        name: "success",
        view: 16.0,
        body: r#"<path d="m3 8 3 3 7-7" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
    };
    static FAIL: Icon = Icon {
        name: "failure",
        view: 16.0,
        body: r#"<path d="m4 4 8 8m0-8-8 8" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
    };
    static MINUS: Icon = Icon {
        name: "neutral",
        view: 16.0,
        body: r#"<path d="M3 8h10" stroke="currentColor" stroke-width="1.5" stroke-linecap="round"/>"#,
    };
    static HELP: Icon = Icon {
        name: "unknown",
        view: 16.0,
        body: r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor"/><path d="M6 6a2 2 0 1 1 3 1.7L8 9m0 2v.5" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
    };
    let (glyph, color, label) = match value {
        Outcome::Running => {
            return busy_icon(&CLOCK, 14.0, k);
        }
        Outcome::Success => (&CHECK, k.c.success.fg, "Succeeded"),
        Outcome::Failure => (&FAIL, k.c.danger.fg, "Failed"),
        Outcome::Interrupted => (&MINUS, k.c.warning.fg, "Interrupted"),
        Outcome::Neutral => (&MINUS, k.c.text_muted, "Neutral"),
        Outcome::Unknown => (&HELP, k.c.text_muted, "Unknown"),
    };
    icon(glyph, 14.0)
        .color(color)
        .label(label)
        .key(format!("status-{}", glyph.name))
}

pub static FOLDER: Icon = Icon {
    name: "folder",
    view: 16.0,
    body: r#"<path d="M2 4h4l1.5 2H14v7H2V4Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
pub static FILE: Icon = Icon {
    name: "file",
    view: 16.0,
    body: r#"<path d="M4 1.5h5l3 3v10H4zM9 1.5v3h3M6 8h4M6 10.5h4" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
pub static TERMINAL: Icon = Icon {
    name: "terminal",
    view: 16.0,
    body: r#"<rect x="1.5" y="2.5" width="13" height="11" rx="2" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="m4 6 2 2-2 2m4 0h3" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(crate) static COMPUTER: Icon = Icon {
    name: "computer",
    view: 16.0,
    body: r#"<rect x="1.5" y="2" width="13" height="9" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M5 14h6M8 11v3" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};
pub(crate) static SERVER: Icon = Icon {
    name: "server",
    view: 16.0,
    body: r#"<rect x="1.5" y="2" width="13" height="5" rx="1.3" fill="none" stroke="currentColor" stroke-width="1.2"/><rect x="1.5" y="9" width="13" height="5" rx="1.3" fill="none" stroke="currentColor" stroke-width="1.2"/><circle cx="4.5" cy="4.5" r=".8" fill="currentColor"/><circle cx="4.5" cy="11.5" r=".8" fill="currentColor"/>"#,
};
pub static EDIT: Icon = Icon {
    name: "edit",
    view: 16.0,
    body: r#"<path d="m9.5 2.5 4 4m-10 7 1-4 7-7a1.4 1.4 0 0 1 2 2l-7 7-4 1Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
pub static TOOL: Icon = Icon {
    name: "tool",
    view: 16.0,
    body: r#"<path d="M9 2a4 4 0 0 0-4 5l-3 4a1.8 1.8 0 0 0 3 2l4-4a4 4 0 0 0 5-4l-3 2-2-2 2-3Z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
pub static BRAIN: Icon = Icon {
    name: "brain",
    view: 24.0,

    body: r#"<path d="M12 18V5M15 13a4.17 4.17 0 0 1-3-4 4.17 4.17 0 0 1-3 4M17.707 6.294A3 3 0 1 0 12 5a3 3 0 1 0-5.707 1.294M17.996 5.125a4 4 0 0 1 2.526 5.77M18 18a4 4 0 0 0 2-7.465M19.967 17.482a4 4 0 1 1-7.967.517 4 4 0 1 1-7.967-.517M6 18a4 4 0 0 1-2-7.465M6.004 5.125a4 4 0 0 0-2.526 5.77" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static CLOCK: Icon = Icon {
    name: "clock",
    view: 16.0,
    body: r#"<circle cx="8" cy="8" r="6" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M8 4.5V8l2.5 1.5" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static BRANCH: Icon = Icon {
    name: "branch",
    view: 16.0,
    body: r#"<circle cx="4" cy="3" r="1.7" fill="none" stroke="currentColor"/><circle cx="4" cy="13" r="1.7" fill="none" stroke="currentColor"/><circle cx="12" cy="4" r="1.7" fill="none" stroke="currentColor"/><path d="M4 5v6m0-2c6 0 8-1 8-3" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
};
pub(crate) static PULL_REQUEST: Icon = Icon {
    name: "git-pull-request",
    view: 16.0,
    body: r#"<path fill="currentColor" d="M1.5 3.25a2.25 2.25 0 1 1 3 2.122v5.256a2.251 2.251 0 1 1-1.5 0V5.372A2.25 2.25 0 0 1 1.5 3.25Zm5.677-.177L9.573.677A.25.25 0 0 1 10 .854V2.5h1A2.5 2.5 0 0 1 13.5 5v5.628a2.251 2.251 0 1 1-1.5 0V5a1 1 0 0 0-1-1h-1v1.646a.25.25 0 0 1-.427.177L7.177 3.427a.25.25 0 0 1 0-.354ZM3.75 2.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm0 9.5a.75.75 0 1 0 0 1.5.75.75 0 0 0 0-1.5Zm8.25.75a.75.75 0 1 0 1.5 0 .75.75 0 0 0-1.5 0Z"/>"#,
};
pub static SETTINGS: Icon = Icon {
    name: "settings",
    view: 16.0,
    body: r#"<path d="m6 2 .5-1h3L10 3l2 1 1.5-.1 1.5 2.6L14 8l.5 1.5-1.5 2.6-2-.1-1 1-.5 2h-3L6 13l-2-1-1.5.1L1 9.5 2 8l-.5-1.5L3 3.9l2 .1 1-1Z" fill="none" stroke="currentColor" stroke-width="1"/><circle cx="8" cy="8" r="2.3" fill="none" stroke="currentColor"/>"#,
};
pub static BELL: Icon = Icon {
    name: "notifications",
    view: 16.0,
    body: r#"<path d="M12 6a4 4 0 0 0-8 0v3l-1.5 2h11L12 9V6ZM6.5 13a1.5 1.5 0 0 0 3 0" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static REFRESH: Icon = Icon {
    name: "refresh",
    view: 16.0,
    body: r#"<path d="M13 6a5 5 0 0 0-8-3L2 6m0-4v4h4M3 10a5 5 0 0 0 8 3l3-3m0 4v-4h-4" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static CHOICE: Icon = Icon {
    name: "choice",
    view: 16.0,
    body: r#"<path d="m5 6 3-3 3 3m-6 4 3 3 3-3" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static SLIDERS: Icon = Icon {
    name: "sliders",
    view: 16.0,
    body: r#"<path d="M2.5 4h2m4 0h5M2.5 8h6m4 0h1M2.5 12h3m4 0h4" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/><circle cx="6.5" cy="4" r="1.5" fill="none" stroke="currentColor" stroke-width="1.2"/><circle cx="10.5" cy="8" r="1.5" fill="none" stroke="currentColor" stroke-width="1.2"/><circle cx="7.5" cy="12" r="1.5" fill="none" stroke="currentColor" stroke-width="1.2"/>"#,
};
pub static SUBAGENTS: Icon = Icon {
    name: "subagents",
    view: 16.0,
    body: r#"<path d="M8 2 2 5.5 8 9l6-3.5L8 2ZM2 8.5 8 12l6-3.5M2 11.5 8 15l6-3.5" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static QUEUE: Icon = Icon {
    name: "queue",
    view: 16.0,
    body: r#"<path d="M2 4h9M2 8h6M2 12h6m4-5v6m-3-3h6" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
};
pub static EXPAND: Icon = Icon {
    name: "expand-pane",
    view: 16.,
    body: r#"<path d="M9.5 2.5h4v4m0-4L9 7M6.5 13.5h-4v-4m0 4L7 9" fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static EXTERNAL: Icon = Icon {
    name: "external",
    view: 16.0,
    body: r#"<path d="M9 2h5v5m0-5L7 9M6 3H3v10h10v-3" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static ARCHIVE: Icon = Icon {
    name: "archive",
    view: 16.0,
    body: r#"<path d="M2 2h12v3H2zM3 5v9h10V5M6 8h4" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
pub static TRASH: Icon = Icon {
    name: "trash",
    view: 16.0,
    body: r#"<path d="M2 4h12M6 4V2h4v2M3.5 4l.7 9a1 1 0 0 0 1 1h5.6a1 1 0 0 0 1-1l.7-9M6.5 7v4m3-4v4" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static MORE: Icon = Icon {
    name: "more",
    view: 16.0,
    body: r#"<circle cx="3" cy="8" r="1" fill="currentColor"/><circle cx="8" cy="8" r="1" fill="currentColor"/><circle cx="13" cy="8" r="1" fill="currentColor"/>"#,
};
pub static BACK: Icon = Icon {
    name: "back",
    view: 16.0,
    body: r#"<path d="m10 3-5 5 5 5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub(crate) static REPLY: Icon = Icon {
    name: "reply",
    view: 16.0,
    body: r#"<path d="M3 3v5a2 2 0 0 0 2 2h8m-3.5-3.5L13 10l-3.5 3.5" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static PIN: Icon = Icon {
    name: "pin",
    view: 16.0,
    body: r#"<path d="M9.5 2.5 13.5 6.5 12 8l-1.5-.5L8 10l.5 2-1.2 1.2L5.5 11.4 2.5 14l2.6-3-1.8-1.8L4.5 8l2 .5L9 6 8.5 4.5z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static FORK: Icon = Icon {
    name: "fork",
    view: 16.0,
    body: r#"<circle cx="4.5" cy="3.5" r="1.4" fill="none" stroke="currentColor" stroke-width="1.2"/><circle cx="11.5" cy="3.5" r="1.4" fill="none" stroke="currentColor" stroke-width="1.2"/><circle cx="8" cy="12.5" r="1.4" fill="none" stroke="currentColor" stroke-width="1.2"/><path d="M4.5 4.9v1.8a2.8 2.8 0 0 0 2.8 2.8h1.4a2.8 2.8 0 0 0 2.8-2.8V4.9M8 9.5v1.6" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#,
};
pub static BOOKMARK: Icon = Icon {
    name: "bookmark",
    view: 16.0,
    body: r#"<path d="M4 2.5h8v11L8 10.7 4 13.5z" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/>"#,
};
pub static PEACEFUL: Icon = Icon {
    name: "peaceful",
    view: 16.0,
    body: r#"<path d="M13.4 2.3C10.7 4.2 7.3 3.1 4.7 5.5a4.3 4.3 0 0 0-.5 5.9c1.7 1.9 5 1.8 7-.3 2.2-2.3 2.6-5.9 2.2-8.8ZM2.3 13.7c1.6-3.1 4-5.3 7-6.6" fill="none" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static PEACEFUL_FILLED: Icon = Icon {
    name: "peaceful-filled",
    view: 16.0,
    body: r#"<path d="M14 2.2a.6.6 0 0 0-.95-.4c-2.5 1.7-6 .7-8.75 3.25a4.9 4.9 0 0 0-.85 6.35l-1.7 2.1a.6.6 0 0 0 1.05.6C4.4 10.8 7 8.3 10.3 6.9c-2.5 1.8-4.2 3.7-5.4 5.7 2.1 1.2 5 .7 6.75-1.1C14.1 9 14.4 5.2 14 2.2Z" fill="currentColor"/>"#,
};

pub fn provider_name(provider: caelum_core::application::Provider) -> &'static str {
    provider.name()
}

static ANTIGRAVITY_PROVIDER: Icon = Icon {
    name: "provider-antigravity",
    view: 24.0,
    body: r#"<path d="M2 18c4 0 5-13 10-13s6 13 10 13" fill="none" stroke="currentColor" stroke-width="3.5" stroke-linecap="round"/>"#,
};

static PI_PROVIDER: Icon = Icon {
    name: "provider-pi",
    view: 24.0,
    body: r#"<path d="M3 7h18M8 7v8c0 2-1 3-2 4m10-12v9c0 2 1 3 3 2" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"/>"#,
};

/// One quiet monochrome provider mark for rows, tabs and headings, including
/// providers without a model catalog brand mark.
pub fn provider_glyph(provider: caelum_core::application::Provider) -> &'static Icon {
    provider_glyph_named(provider.name())
}

pub fn provider_glyph_named(name: &str) -> &'static Icon {
    match name.to_ascii_lowercase().as_str() {
        "antigravity" => &ANTIGRAVITY_PROVIDER,
        "pi" => &PI_PROVIDER,
        _ => crate::models::brand_glyph(name).unwrap_or(&crate::ORBIT),
    }
}

pub fn sidebar_collapse(s: &crate::Workspace, k: &Kit) -> Option<El> {
    s.sidebar.is_open().then(|| {
        crate::quiet_button(&rune_kit::shell::SIDEBAR, "Hide sidebar")
            .on_press(|s: &mut crate::Workspace| s.sidebar.set_open(false))
            .build(k)
            .expanded(true)
            .key("sidebar-toggle")
    })
}

pub fn caption(value: impl Into<String>, k: &Kit) -> El {
    text(value.into())
        .font(k.ty.small)
        .color(k.c.text_muted)
        .wrap()
}

pub fn metadata(value: impl Into<String>, k: &Kit) -> El {
    text(value.into())
        .font(k.ty.small.mono())
        .color(k.c.text_muted)
}

pub fn cpu_history(host: &caelum_core::host_stats::HostHistory, k: &Kit) -> El {
    let mut bars = row()
        .w(44.)
        .h(16.)
        .gap(1.5)
        .items_end()
        .justify_end()
        .a11y_hidden();
    let values = &host.cpu_history;
    for &pct in values.iter().skip(values.len().saturating_sub(10)) {
        bars = bars.child(
            rune::el()
                .w(3.)
                .h((pct / 100. * 14.).max(2.))
                .radius(1.)
                .fill(k.alpha(k.c.text_accent, 0.8)),
        );
    }
    bars
}

pub fn section(title: &str, description: &str, k: &Kit) -> El {
    col()
        .w_full()
        .gap(6.0)
        .pb(12.0)
        .child(
            text(title)
                .font(crate::theme::section_title())
                .color(k.c.text_base)
                .wrap(),
        )
        .children((!description.is_empty()).then(|| caption(description, k)))
}

pub fn session_row(title: &str, subtitle: &str, selected: bool, k: &Kit) -> SidebarRow {
    SidebarRow::new(title)
        .height(56.0)
        .avatar(rune::el())
        .title_style(TextStyle::new(12.0, 400.0).lh(20.0))
        .subtitle(subtitle)
        .subtitle_style(TextStyle::new(10.0, 400.0).lh(18.0))
        .subtitle_color(k.c.text_muted)
        .selected(selected)
}

pub fn selected_row(element: El, selected: bool, k: &Kit) -> El {
    let element = element.radius(k.radius.md);
    if selected {
        element.fill(k.c.pressed)
    } else {
        element
    }
}

pub fn activity_color(
    activity: &caelum_core::application::presentation::Activity,
    k: &Kit,
) -> rune::Color {
    use caelum_core::application::presentation::ActivityKind;
    match activity.kind {
        ActivityKind::Input | ActivityKind::Retrying | ActivityKind::Stopping => k.c.warning.fg,
        _ => k.c.text_accent,
    }
}

pub fn empty(title: &str, detail: &str, k: &Kit) -> El {
    col()
        .w_full()
        .py(48.0)
        .px(24.0)
        .gap(6.0)
        .items_center()
        .child(
            icon(&MATRIX, 24.)
                .color(k.c.icon_faint)
                .mb(10.)
                .a11y_hidden(),
        )
        .child(
            text(title)
                .font(crate::theme::section_title())
                .color(k.c.text_base)
                .wrap(),
        )
        .children((!detail.is_empty()).then(|| caption(detail, k)))
}
