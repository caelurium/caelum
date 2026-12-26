use rune::{El, col, el, icon, row, text};
use rune_kit::Kit;

use super::results::{Child, Group};
use super::{Choice, activate};
use crate::{
    Workspace,
    code_view::source_key,
    live::{Live, live_mut},
    panels::Screen,
    ui,
};

fn title(name: &str, selected: bool, k: &Kit) -> El {
    row()
        .min_w(0.0)
        .center_y()
        .gap(6.0)
        .child(
            text(name)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate_middle()
                .help_when_truncated(name)
                .min_w(0.0)
                .shrink(),
        )
        .children(selected.then(|| selection(k)))
}

pub(super) fn home(l: &Live, k: &Kit, choice: Choice, focused: Option<&Choice>) -> El {
    let folder = choice == Choice::OpenFolder;
    let (glyph, label) = if folder {
        (&ui::FOLDER, "Open folder…")
    } else {
        (&ui::navigation::CHAT_ICON, "No project")
    };
    let selected = !folder && l.app.home.draft.project.is_none();
    k.interactive(
        row()
            .w_full()
            .h(32.0)
            .px(8.0)
            .gap(7.0)
            .radius(6.0)
            .center_y()
            .child(icon(glyph, 16.).color(k.c.icon_muted).a11y_hidden())
            .child(title(label, selected, k).grow(1.))
            .children(folder.then(|| ui::caption(ui::shortcut("⌘O"), k))),
    )
    .key(choice.key())
    .role("button")
    .label(label)
    .description(if folder {
        "Choose a project folder"
    } else {
        "Continue without a project"
    })
    .fill(super::super::focus_fill(focused == Some(&choice), k))
    .focusable(true)
    .focus_selected(selected)
    .focus_ring(1.0, -1.0, k.c.border_focus)
    .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| activate(s, &choice, tx))
}

pub(super) fn group(l: &Live, k: &Kit, group: &Group, focused: Option<&Choice>) -> El {
    let root = project(l, k, group, focused);
    let container = col()
        .w_full()
        .role("group")
        .label(format!("Destinations for {}", group.name))
        .key(source_key(&group.project, "launch-group"))
        .child(root);
    if group.children.is_empty() {
        return container;
    }

    // The original sidebar's inset and rail keep checkouts attached to their project.
    let mut children = col()
        .w_full()
        .gap(2.0)
        .pl(25.0)
        .pb(4.0)
        .key(source_key(&group.project, "picker-children"))
        .child(
            el().w(1.0)
                .fill(k.c.border_muted)
                .pin(Some(17.0), Some(3.0), None, Some(6.0))
                .a11y_hidden(),
        );
    let mixed = group
        .children
        .first()
        .is_some_and(|child| child.vm.is_none())
        && group
            .children
            .last()
            .is_some_and(|child| child.vm.is_some());
    for section in group
        .children
        .chunk_by(|a, b| a.vm.is_some() == b.vm.is_some())
    {
        let kind = if section[0].vm.is_some() {
            "VMs"
        } else {
            "Worktrees"
        };
        let mut rows = col().w_full().gap(2.0).role("group").label(kind);
        if mixed {
            rows = rows.child(ui::caption(kind, k).px(8.0));
        }
        for child in section {
            rows = rows.child(checkout(l, k, group, child, focused));
        }
        children = children.child(rows);
    }
    container.child(children)
}

pub(super) fn project_content(
    badge: El,
    name: &str,
    selected: bool,
    detail: Option<&str>,
    k: &Kit,
) -> El {
    let label = col()
        .min_w(0.0)
        .grow(1.0)
        .child(title(name, selected, k))
        .children(detail.map(|path| ui::caption(path, k).truncate_middle()));
    row()
        .h(if detail.is_some() { 42.0 } else { 32.0 })
        .min_w(0.0)
        .px(8.0)
        .gap(7.0)
        .radius(6.0)
        .center_y()
        .child(badge)
        .child(label)
}

fn project(l: &Live, k: &Kit, group: &Group, focused: Option<&Choice>) -> El {
    let choice = Choice::Project(group.project.clone());
    let key = if group.parent_matches {
        choice.key()
    } else {
        source_key(&group.project, "heading")
    };
    let detail = if !group.available {
        Some(format!("Unavailable · {}", group.project))
    } else if let Some(branch) = &group.matched_branch {
        Some(if group.duplicate_name {
            format!("{branch} · {}", group.project)
        } else {
            branch.clone()
        })
    } else {
        group.duplicate_name.then(|| group.project.clone())
    };
    let content = project_content(
        l.feed.project_badge(&l.app, Some(&group.project), k),
        &group.name,
        group.selected,
        detail.as_deref(),
        k,
    )
    .grow(1.);
    let mut header = row().w_full().center_y().radius(6.0).hover_group();
    let primary = if group.parent_matches {
        if group.available {
            header = header
                .fill(super::super::focus_fill(focused == Some(&choice), k))
                .hover_fill(k.c.hover);
        }
        content
            .press(k.c.pressed)
            .role("button")
            .label(if l.panels.screen == Screen::Home {
                format!("Use project {} for this draft", group.name)
            } else {
                format!("Open project {}", group.name)
            })
            .disabled(!group.available)
            .focusable(group.available)
            .focus_selected(group.selected)
            .focus_ring(1.0, -1.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| activate(s, &choice, tx))
    } else {
        content.role("heading").label(&group.name)
    };
    let close = crate::checkouts::close_project_button(l, k, &group.project, &key);
    header = header
        .child(crate::context::project(
            primary
                .description(format!("Main checkout · {}", group.project))
                .key(&key),
            group.project.clone(),
            key,
        ))
        .child(close);
    if let Some((count, kind)) = group.disclosure {
        let path = group.project.clone();
        let available = group.available;
        let verb = if group.expanded { "Hide" } else { "Show" };
        let plural = if count == 1 { "" } else { "s" };
        let summary = format!("{count} {kind}{plural}");
        let label = format!("{verb} {summary} for {}", group.name);
        let toggle = k
            .interactive(
                row()
                    .h(28.0)
                    .px(8.0)
                    .gap(4.0)
                    .radius(5.0)
                    .center_y()
                    .children(
                        (!group.expanded && group.current_child.is_some()).then(|| selection(k)),
                    )
                    .child(if group.expanded {
                        ui::caption(&summary, k)
                    } else {
                        ui::metadata(count.to_string(), k)
                    })
                    .child(ui::disclosure(group.expanded, k)),
            )
            .key(source_key(&path, "disclosure"))
            .role("button")
            .label(&label)
            .expanded(group.expanded)
            .focusable(true)
            .focus_ring(1.0, -1.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                if let Some(state) = live_mut(s).panels.palette_mut()
                    && let super::Mode::Projects(picker) = &mut state.mode
                {
                    if !picker.expanded.remove(&path) {
                        picker.expanded.insert(path.clone());
                    }
                    state.destination = available.then(|| Choice::Project(path.clone()));
                }
            });
        header = header.child(match &group.current_child {
            Some(current) => toggle.description(current).help(current),
            None if !group.expanded => toggle.help(summary),
            None => toggle,
        });
    }
    header
}

fn checkout(l: &Live, k: &Kit, group: &Group, child: &Child, focused: Option<&Choice>) -> El {
    let choice = child.choice();
    let key = choice.key();
    let name = &child.name;
    let home = l.panels.screen == Screen::Home;
    let label = match (child.vm.is_some(), home) {
        (true, true) => format!("Continue draft on VM {name}"),
        (true, false) => format!("Open VM session on {name}"),
        (false, true) => format!("Use worktree {name} for this draft"),
        (false, false) => format!("Open worktree {name}"),
    };
    let has_detail = !child.detail.is_empty();
    let item = k
        .interactive(
            row()
                .w_full()
                .h(if has_detail { 42.0 } else { 32.0 })
                .px(8.0)
                .gap(7.0)
                .radius(6.0)
                .center_y()
                .children(group.disclosure.is_none().then(|| {
                    let glyph = if child.vm.is_some() {
                        &ui::SERVER
                    } else {
                        &ui::BRANCH
                    };
                    icon(glyph, 14.0).color(k.c.icon_muted).a11y_hidden()
                }))
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(1.0)
                        .child(
                            text(name)
                                .font(k.ty.ui)
                                .color(k.c.text_base)
                                .truncate_middle()
                                .help_when_truncated(name),
                        )
                        .children(
                            has_detail.then(|| ui::caption(&child.detail, k).truncate_middle()),
                        ),
                )
                .children(child.selected.then(|| selection(k))),
        )
        .fill(super::super::focus_fill(focused == Some(&choice), k))
        .key(&key)
        .role("button")
        .label(label)
        .description(child.description())
        .disabled(!child.available)
        .focusable(child.available)
        .focus_selected(child.selected)
        .focus_ring(1.0, -1.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| activate(s, &choice, tx));
    let item = match &child.branch {
        Some(branch) if !child.detail.contains(branch) => item.help(branch),
        _ => item,
    };
    if let Some(id) = &child.vm {
        crate::context::remote_checkout(item, id.clone(), key)
    } else {
        crate::context::worktree(item, group.project.clone(), child.path.clone(), key)
    }
}

fn selection(k: &Kit) -> El {
    icon(k.glyph.check_small, 14.0)
        .key("picker-selection")
        .color(k.c.icon_base)
        .a11y_hidden()
}
