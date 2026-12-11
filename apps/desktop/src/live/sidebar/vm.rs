use super::{live, row::Card};
use crate::{Workspace, panels::Screen, ui};
use caelum_core::remote::{Turn, VmLink};
use rune::{El, col, icon};
use rune_kit::Kit;

pub(super) fn view(s: &Workspace, k: &Kit, link: &VmLink, position: usize, count: usize) -> El {
    let l = live(s);
    let app = &l.app;
    let Some((c, t)) = link.resolve(&app.remote.saved) else {
        return col();
    };
    let current = c.thread.editor_key(&link.checkout) == link.thread;
    let selected = current
        && l.panels.screen == Screen::Remote
        && app.remote.saved.selected.as_ref() == Some(&link.checkout);
    let available = app.can_open_vm_thread(link);
    let title = t.title();
    let project = crate::checkouts::project_name(app, app.group_path(&c.source.project));
    let provider = t.provider.name();
    let age = super::age(t.last_activity, l.feed.displayed_at()).0;
    let branch = c.branch().unwrap_or_else(|| c.title());
    let destination = c
        .branch()
        .map_or_else(|| c.title().to_owned(), |b| format!("{} · {b}", c.title()));
    let mark = (t.turn() != &Turn::Idle)
        .then(|| icon(&ui::CLOCK, 10.0).color(k.c.text_accent).a11y_hidden());
    let card = Card {
        glyph: Some(
            icon(ui::provider_glyph_named(provider), 14.0)
                .color(k.c.icon_muted)
                .a11y_hidden(),
        ),
        project,
        pull_request: None,
        status: None,
        detail: branch,
        title,
        age: &age,
        mark,
        actions: None,
    }
    .build(k, selected, position, count)
    .description(format!("{project}, VM {destination}, {provider}"))
    .help(if available {
        format!(
            "{title}\nVM {destination}\n{} · {provider}",
            c.source.repository
        )
    } else {
        format!("Finish the current VM operation to switch to {title}.")
    })
    .disabled(!available)
    .focusable(available);
    let target = link.clone();
    let card = card.on_press(move |s: &mut Workspace| {
        crate::remote::open_session_row(s, &target);
        s.finish_sidebar_navigation();
    });
    ui::selected_row(card, selected, k).mb(4.)
}
