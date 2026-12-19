use super::{live, row::Card};
use crate::{Workspace, panels::Screen, ui};
use caelum_core::remote::{Turn, VmLink};
use rune::{El, col};
use rune_kit::Kit;

pub(super) fn view(
    s: &Workspace,
    k: &Kit,
    link: &VmLink,
    position: usize,
    count: usize,
    projects: bool,
    switcher: Option<&str>,
) -> El {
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
    let root = app.group_path(&c.source.project);
    let provider = t.provider.name();
    let age = super::age(t.last_activity, l.feed.displayed_at()).0;
    let destination = crate::checkouts::vm_context(app, c);
    let mark = (t.turn() != &Turn::Idle).then(|| ui::busy_icon(&ui::MATRIX, 12., k));
    let draft = !selected && mark.is_none() && !t.draft.trim().is_empty();
    let mut indicator_help = super::row::provider_help(provider, t.model.as_deref());
    if draft {
        indicator_help.push_str("\nDraft");
    }
    let detail = if draft {
        ""
    } else if !projects && (switcher != Some(root) || !super::search_query(&l.panels).is_empty()) {
        crate::checkouts::project_name(app, root)
    } else if s.sidebar.width() >= super::row::BRANCH_WIDTH {
        c.branch().unwrap_or_default()
    } else {
        ""
    };
    let card = Card {
        grouped: projects,
        unread: false,
        indicator_help: &indicator_help,
        child: None,
        owner: Some(c.title()),
        pull_request: None,
        summary: None,
        status: draft.then_some(("Draft", "Draft", k.c.text_muted, None)),
        detail,
        machine: Some(&destination),
        title,
        age: &age,
        mark,
        actions: None,
    }
    .build(k, selected, position, count)
    .description(format!("{destination}, {indicator_help}"))
    .disabled(!available)
    .focusable(available);
    let card = if available {
        card
    } else {
        card.help(format!(
            "Finish the current VM operation to switch to {title}."
        ))
        .help_side(rune::Side::Right)
    };
    let target = link.clone();
    let card = card.on_press(move |s: &mut Workspace| {
        crate::remote::open_session_row(s, &target);
        s.finish_sidebar_navigation();
    });
    ui::selected_row(card, selected, k).mb(4.)
}
