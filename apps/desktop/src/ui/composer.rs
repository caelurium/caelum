use rune::{El, col};
use rune_kit::{Kit, ScrollBar, ScrollBarStyle};

impl super::Button {
    pub(crate) fn build_composer_action(mut self, k: &Kit) -> El {
        self.0 = self.0.label_with(|_, _| rune::el().size(0., 0.));
        self.build(k).size(32., 32.).gap(0.).px(0.)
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
    content
        .w_full()
        .padding(12.)
        .radius(k.radius.lg + 5.)
        .gradient(k.c.layer_02, k.c.layer_01)
        .border(1., k.c.border_base)
        .focus_within_ring(1., 0., k.c.border_strong)
        .focus_within_flat()
        .matched("draft-surface")
        .matched_motion(k.motion.disclosure)
        .matched_crop()
        .matched_in_place()
        .on_press(|_: &mut crate::Workspace| {})
}
