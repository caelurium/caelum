use rune::{El, col};
use rune_kit::{Kit, ScrollBar};

impl super::Button {
    pub(crate) fn build_composer_action(mut self, k: &Kit) -> El {
        if rune::memo::window_layout("composer-controls").is_some_and(|r| r[2] < 340.) {
            self.0 = self.0.label_with(|_, _| rune::el().size(0., 0.));
            self.build(k).size(32., 32.).gap(0.).px(0.)
        } else {
            self.build(k)
        }
    }
}

pub(crate) fn composer_editor(input: El, minimum: f32, maximum: f32) -> El {
    rune::auto_grow(input, 2, 24)
        .key("composer-editor")
        .px(4.)
        .py(4.)
        .min_h(minimum)
        .max_h(maximum)
}

fn dock(padding: f32) -> El {
    col().w_full().max_w(840.).px(padding).pb(18.)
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
                    .scroll_bar(k),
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
    let rim =
        k.c.border_strong
            .mix(rune::Color::WHITE, if k.dark { 0.08 } else { 0.25 });
    content
        .w_full()
        .padding(12.)
        .radius(14.)
        .fill(k.alpha(k.c.layer_02, 0.96))
        .gradient(
            k.alpha(rune::Color::WHITE, if k.dark { 0.025 } else { 0.2 }),
            k.alpha(k.c.bg_deep, if k.dark { 0.03 } else { 0.06 }),
        )
        .border_gradient(1., rim, k.c.border_base)
        .box_shadow(rune::Shadow {
            y: 1.,
            color: k.alpha(rune::Color::WHITE, if k.dark { 0.04 } else { 0.65 }),
            inset: true,
            ..Default::default()
        })
        .shadow(
            2.,
            12.,
            k.alpha(rune::Color::BLACK, if k.dark { 0.24 } else { 0.04 }),
        )
        .on_press(|_: &mut crate::Workspace| {})
}
