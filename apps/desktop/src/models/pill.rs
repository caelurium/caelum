use super::{Owner, Source, brand::Brand, effort, open};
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
    let options = owner.read_options(l);
    let id = options.model.as_deref().or(source.default_model(&l.app));
    let model = id.and_then(|id| source.model(&l.app, id));
    let name =
        model
            .map(|m| m.name.as_str())
            .or(id)
            .unwrap_or(if matches!(source, Source::Boat(..)) {
                "Boat default"
            } else {
                "Provider default"
            });
    // Prefer the model's brand when a provider serves several companies.
    let vendor = model
        .and_then(|m| m.provider.as_ref())
        .map_or("", |p| p.id.as_str());
    let mark = id
        .and_then(|id| Brand::model(id, name, vendor))
        .map_or_else(
            || icon(glyph(&source), 14.).color(k.c.icon_base).a11y_hidden(),
            |brand| brand.mark(14., k),
        );
    let enabled = owner.editable(l);
    let expanded = l.models.browsing().is_some();
    let effort = effort::display(model, options.effort.as_deref());
    let fast = owner.supports_fast_mode()
        && model
            .and_then(|model| Owner::fast_tier(model, &options))
            .is_some_and(|(_, enabled)| enabled);
    let detail = match (effort, fast) {
        (Some(level), true) => Some(format!("{level} · Fast").into()),
        (None, true) => Some("Fast".into()),
        (level, false) => level,
    };
    let detail = detail.as_deref();
    let value = detail.map_or_else(|| name.to_owned(), |detail| format!("{name} · {detail}"));
    let face = row()
        .min_w(48.)
        .max_w(232.)
        .shrink()
        .center_y()
        .gap(5.)
        .child(mark)
        .child(
            text(name)
                .font(k.ty.small_medium)
                .color(k.c.text_base)
                .min_w(0.)
                .shrink()
                .truncate(),
        )
        .children(detail.map(|detail| {
            text(format!("· {detail}"))
                .font(k.ty.small)
                .color(k.c.text_muted)
                .group_color(k.c.text_base)
                .max_w(if fast { 120. } else { 88. })
                .truncate()
                .shrink_by(0.)
        }));
    row()
        .key("composer-model-effort")
        .min_w(0.)
        .shrink()
        .center_y()
        .gap(4.)
        .children(context)
        .child(
            ui::composer_control(face, expanded, k)
                .key(owner.model_trigger())
                .role("combobox")
                .label("Model")
                .a11y_value(&value)
                .help(format!("{} · {value}", source.name()))
                .expanded(expanded)
                .disabled(!enabled)
                .focusable(enabled)
                .focus_ring(1.5, 0., k.c.border_focus)
                .on_press(|s: &mut Workspace| open(s, None)),
        )
}
