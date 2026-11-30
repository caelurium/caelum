use super::{Menu, Owner, Source, brand::Brand, effort, open};
use crate::{Workspace, live::live};
use rune::{El, Icon, el, icon, row, text};
use rune_kit::Kit;

pub(super) fn glyph(source: &Source) -> &'static Icon {
    match source.id() {
        "codex" => Brand::OpenAi.glyph(),
        "opencode" => Brand::OpenCode.glyph(),
        "antigravity" => &Icon {
            name: "provider-antigravity",
            view: 24.,
            body: r#"<path d="M2 18c4 0 5-13 10-13s6 13 10 13" fill="none" stroke="currentColor" stroke-width="3.5" stroke-linecap="round"/>"#,
        },
        _ => &Icon {
            name: "provider-pi",
            view: 24.,
            body: r#"<path d="M3 7h18M8 7v8c0 2-1 3-2 4m10-12v9c0 2 1 3 3 2" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round"/>"#,
        },
    }
}

pub(crate) fn pill(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let Some(owner) = Owner::composer(l) else {
        return el();
    };
    let source = owner.source();
    let options = owner.options(l);
    let id = options.model.as_deref().or(source.default_model(&l.app));
    let model = source
        .models(&l.app)
        .iter()
        .find(|m| Some(m.id.as_str()) == id);
    let name =
        model
            .map(|m| m.name.as_str())
            .or(id)
            .unwrap_or(if matches!(source, Source::Boat(..)) {
                "Boat default"
            } else {
                "Provider default"
            });
    let enabled = owner.editable(l);
    let segment = |label: &str, value: &str, open: bool, content: El| {
        k.interactive(content)
            .role("combobox")
            .label(label)
            .a11y_value(value)
            .help(format!("{label}: {value}"))
            .expanded(open)
            .disabled(!enabled)
            .focusable(enabled)
            .focus_ring(1.5, 0., k.c.border_focus)
    };
    let part = row()
        .h(28.)
        .min_w(42.)
        .shrink()
        .center_y()
        .px(8.)
        .gap(6.)
        .radius(12.)
        .child(icon(glyph(&source), 15.).color(k.c.icon_base).a11y_hidden())
        .child(
            text(name)
                .font(k.ty.small_medium)
                .color(k.c.text_base)
                .min_w(0.)
                .shrink()
                .truncate(),
        );
    let mut pill = row()
        .key("composer-model-effort")
        .min_w(0.)
        .shrink()
        .center_y()
        .radius(14.)
        .fill(k.c.layer_01)
        .border(1., k.c.border_base)
        .child(
            segment(
                "Model",
                name,
                l.models.browsing().is_some(),
                part.max_w(174.),
            )
            .key(owner.model_trigger())
            .on_press(|s: &mut Workspace| open(s, None)),
        );
    if id.is_some_and(|id| effort::available(l, &owner, id)) {
        let value = effort::display(model, options.effort.as_deref());
        pill = pill.child(el().w(1.).h(14.).fill(k.c.border_base)).child(
            segment(
                "Reasoning effort",
                value,
                matches!(l.models.menu, Some(Menu::Effort(..))),
                row()
                    .h(28.)
                    .px(8.)
                    .center_y()
                    .w((rune::text::measure(value, &[], k.ty.small, None).0 + 16.).clamp(36., 96.))
                    .radius(12.)
                    .child(
                        text(value)
                            .font(k.ty.small)
                            .color(k.c.text_muted)
                            .min_w(0.)
                            .truncate(),
                    ),
            )
            .key(owner.effort_trigger())
            .on_press(effort::open),
        );
    }
    pill
}
