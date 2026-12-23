use super::{Menu, Owner, Source, brand::Brand, effort, open};
use crate::{Workspace, live::live, ui};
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

pub(crate) fn pill(s: &Workspace, k: &Kit, context: Option<El>) -> El {
    let l = live(s);
    let Some(owner) = Owner::composer(l) else {
        return context.unwrap_or_else(el);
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
    // The agent can serve other companies' models, so only use model metadata.
    let vendor = model
        .and_then(|m| m.provider.as_ref())
        .map_or("", |p| p.id.as_str());
    let brand = id.and_then(|id| Brand::model(id, name, vendor));
    let enabled = owner.editable(l);
    let selector = |label: &str, value: &str, open: bool, mark: Option<Brand>, face: El| {
        let control = row()
            .shrink()
            .center_y()
            .gap(4.)
            .children(mark.map(|brand| {
                icon(brand.glyph(), 14.)
                    .color(k.c.icon_muted)
                    .group_color(k.c.icon_base)
                    .a11y_hidden()
            }))
            .child(face.min_w(0.).shrink().truncate());
        ui::composer_control(control, open, k)
            .role("combobox")
            .label(label)
            .a11y_value(value)
            .help(format!("{label}: {value}"))
            .expanded(open)
            .disabled(!enabled)
            .focusable(enabled)
            .focus_ring(1.5, 0., k.c.border_focus)
    };
    let mut pill = row()
        .key("composer-model-effort")
        .min_w(0.)
        .shrink()
        .center_y()
        .gap(4.)
        .children(context)
        .child(
            selector(
                "Model",
                name,
                l.models.browsing().is_some(),
                brand,
                text(name).font(k.ty.small_medium).color(k.c.text_base),
            )
            .min_w(42.)
            .max_w(174.)
            .key(owner.model_trigger())
            .on_press(|s: &mut Workspace| open(s, None)),
        );
    if id.is_some_and(|id| effort::available(l, &owner, id)) {
        let value = effort::display(model, options.effort.as_deref());
        pill = pill.child(
            selector(
                "Reasoning effort",
                value,
                matches!(l.models.menu, Some(Menu::Effort(..))),
                None,
                text(value)
                    .font(k.ty.small)
                    .color(k.c.text_muted)
                    .group_color(k.c.text_base),
            )
            .min_w(36.)
            .max_w(96.)
            .key(owner.effort_trigger())
            .on_press(effort::open),
        );
    }
    pill
}
