use rune::{Color, El, col, row};
use rune_kit::{Kit, ScrollBar, ScrollBarStyle};

impl super::Button {
    pub(crate) fn build_composer_action(mut self, k: &Kit) -> El {
        self.0 = self.0.label_with(|_, _| rune::el().size(0., 0.));
        self.build(k).size(32., 32.).gap(0.).px(0.)
    }

    pub(crate) fn build_composer_tool(self, k: &Kit) -> El {
        let tool = self
            .variant(rune_kit::ButtonVariant::GhostMuted)
            .build_composer_action(k);
        composer_control(tool, false, k)
    }
}

pub(crate) fn composer_control(control: El, open: bool, k: &Kit) -> El {
    // A hover group also lights the control when reached by keyboard.
    let control = control
        .h(28.)
        .px(7.)
        .radius(super::Button::RADIUS)
        .self_center()
        .hover_group();
    if open {
        control
            .fill(k.c.hover)
            .hover(Color::TRANSPARENT)
            .press(Color::TRANSPARENT)
    } else {
        k.interactive(control.fill(Color::TRANSPARENT))
    }
}

pub(crate) fn composer_editor(input: El, minimum: f32, maximum: f32) -> El {
    rune::auto_grow(input, 2, 24)
        .key("composer-editor")
        .px(6.)
        .py(5.)
        .min_h(minimum)
        .max_h(maximum)
}

fn dock(padding: f32) -> El {
    col()
        .w_full()
        .max_w(crate::theme::READING_WIDTH)
        .px(padding)
        .pb(18.)
}

pub(crate) fn composer(input: El, controls: El, context: El, padding: f32, k: &Kit) -> El {
    dock(padding).child(composer_card(input, controls, context, k))
}

pub(crate) fn composer_disclosure(k: &Kit, open: bool) -> El {
    super::inline_action(
        row()
            .center_y()
            .min_w(0.)
            .gap(8.)
            .px(6.)
            .h(28.)
            .radius(k.radius.md)
            .child(super::disclosure(open, k).size(18., 18.).mx(-3.)),
        k,
    )
    .expanded(open)
    .focus_ring(1.5, -1.5, k.c.border_focus)
}

/// Share the context scroller with attachments, keeping the disclosure and the
/// edge above the editor in place as the list scrolls between them.
pub(crate) fn composer_list(section: El, header: El, rows: El, k: &Kit) -> El {
    section
        .mb(-6.) // Cover the context gap with the sticky divider's background.
        .child(header.fill(k.c.layer_02).sticky_top(0.))
        .child(rows)
        .child(
            col()
                .w_full()
                .pt(5.)
                .pb(6.)
                .fill(k.c.layer_02)
                .sticky_bottom(0.)
                .child(super::divider(k)),
        )
}

pub(crate) fn composer_card(input: El, controls: El, context: El, k: &Kit) -> El {
    composer_surface(
        col()
            .key("message-composer")
            .role("form")
            .label("Message composer")
            .focus_return("question-composer")
            .child(
                context
                    .scroll(rune::ScrollSpec {
                        stick_bottom: false,
                    })
                    .scroll_bar_styled(ScrollBarStyle::from_kit(k).webkit_parts(6., 1., 2.)),
            )
            .child(input)
            .child(rune::el().h(6.))
            .child(controls.min_h(32.)),
        k,
    )
}

pub(crate) fn composer_dock(content: El, padding: f32, k: &Kit) -> El {
    dock(padding).child(composer_surface(content, k))
}

pub(crate) fn composer_surface(content: El, k: &Kit) -> El {
    const INSET: f32 = 10.;
    let content = if k.dark {
        content.border(1., k.c.border_base)
    } else {
        content
            .border(1., k.c.border_weak)
            .shadow(2., 8., k.dark_a(0.07))
    };
    content
        .w_full()
        .padding(INSET)
        .radius(super::Button::RADIUS + INSET)
        .fill(k.c.layer_02)
        .hover_border(k.c.border_hover)
        .focus_within_ring(1., 0., k.c.border_strong)
        .focus_within_flat()
        .matched("draft-surface")
        .matched_motion(k.motion.disclosure)
        .matched_crop()
        .matched_in_place()
        .on_press(|_: &mut crate::Workspace| {})
}
