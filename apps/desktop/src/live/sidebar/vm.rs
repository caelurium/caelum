use super::{live, row::Card};
use crate::Workspace;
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
    let selected =
        current && l.managed_thread() && app.remote.saved.selected.as_ref() == Some(&link.checkout);
    let available = app.can_open_vm_thread(link);
    let title = t.title();
    let root = app.group_path(&c.source.project);
    let provider = t.provider.name();
    let age = super::age(t.last_activity, l.feed.displayed_at()).0;
    let destination = crate::checkouts::vm_context(app, c);
    let mark = (t.turn() != &Turn::Idle).then(|| super::row::spinner(k));
    let draft = !selected && !t.draft.trim().is_empty();
    let mut indicator_help = super::row::provider_help(provider, t.model.as_deref());
    if draft {
        indicator_help.push_str("\nDraft");
    }
    let show_project =
        !projects && (switcher != Some(root) || !super::search_query(&l.panels).is_empty());
    let description = format!("{destination}, {indicator_help}");
    let card = Card {
        unread: false,
        indicator_help,
        child: None,
        project: show_project.then(|| crate::checkouts::project_name(app, root)),
        pull_request: None,
        summary: None,
        status: None,
        reminder: draft.then_some("Draft"),
        branch: c.branch(),
        history: None,
        machine: Some((c.title(), &destination)),
        title,
        age,
        mark,
        actions: None,
    }
    .build(k, selected, position, count)
    .description(description)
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
    let target = caelum_core::application::FeedSession::Vm(link.clone());
    card.on_press(move |s: &mut Workspace| {
        super::select_feed(s, &target);
    })
}
