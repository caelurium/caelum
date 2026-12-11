use rune::{El, col, el, icon, row, text};
use rune_kit::Kit;

use super::activate;
use super::results::{Child, Choice, Group};
use crate::{
    Workspace,
    code_view::source_key,
    live::{Live, live_mut},
    panels::Screen,
    ui,
};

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
        .pl(16.0)
        .pr(6.0)
        .pb(4.0)
        .key(source_key(&group.project, "picker-children"))
        .child(
            el().w(1.0)
                .fill(k.c.border_muted)
                .pin(Some(9.0), Some(3.0), None, Some(6.0))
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
        if mixed || group.disclosure.is_none() {
            rows = rows.child(ui::caption(kind, k).px(8.0));
        }
        for child in section {
            rows = rows.child(checkout(l, k, &group.project, child, focused));
        }
        children = children.child(rows);
    }
    container.child(children)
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
    } else {
        group.duplicate_name.then(|| group.project.clone())
    };
    let label = col()
        .min_w(0.0)
        .grow(1.0)
        .child(
            text(&group.name)
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .truncate(),
        )
        .children(
            detail
                .as_deref()
                .map(|path| ui::caption(path, k).truncate_middle()),
        );
    let content = row()
        .h(if detail.is_some() { 42.0 } else { 32.0 })
        .min_w(0.0)
        .grow(1.0)
        .px(8.0)
        .gap(7.0)
        .radius(6.0)
        .center_y()
        .child(l.feed.project_badge(&l.app, &group.project, k))
        .child(label)
        .children(group.selected.then(|| selection(k)));
    let primary = if group.parent_matches {
        k.interactive(content)
            .fill(super::super::focus_fill(focused == Some(&choice), k))
            .role("button")
            .label(if l.panels.screen == Screen::Home {
                format!("Use project {} for this draft", group.name)
            } else {
                format!("Open project {}", group.name)
            })
            .disabled(!group.available)
            .focusable(group.available)
            .focus_selected(group.selected)
            .focus_ring(1.0, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| activate(s, &choice))
    } else {
        content.role("heading").label(&group.name)
    };
    let mut header = row()
        .w_full()
        .center_y()
        .gap(2.0)
        .child(crate::context::project(
            primary
                .description(format!("Main checkout · {}", group.project))
                .key(&key),
            group.project.clone(),
            key,
        ));
    if let Some(label) = &group.disclosure {
        let path = group.project.clone();
        let first_choice = group.first_choice;
        let verb = if group.expanded { "Hide" } else { "Show" };
        let toggle = k
            .interactive(
                row()
                    .h(28.0)
                    .px(6.0)
                    .gap(5.0)
                    .radius(5.0)
                    .center_y()
                    .children(
                        (!group.expanded && group.current_child.is_some()).then(|| selection(k)),
                    )
                    .child(ui::caption(label, k))
                    .child(ui::disclosure(group.expanded, k)),
            )
            .key(source_key(&path, "disclosure"))
            .role("button")
            .label(format!("{verb} worktrees and VMs for {}", group.name))
            .expanded(group.expanded)
            .focusable(true)
            .focus_ring(1.0, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                if let Some(state) = live_mut(s).panels.palette_mut()
                    && let super::Mode::Projects(picker) = &mut state.mode
                {
                    if !picker.expanded.remove(&path) {
                        picker.expanded.insert(path.clone());
                    }
                    state.active = first_choice;
                }
            });
        header = header.child(match &group.current_child {
            Some(current) => toggle.description(current).help(current),
            None => toggle,
        });
    }
    header
}

fn checkout(l: &Live, k: &Kit, project: &str, child: &Child, focused: Option<&Choice>) -> El {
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
    let glyph = if child.vm.is_some() {
        &ui::SERVER
    } else {
        &ui::FOLDER
    };
    let item = k
        .interactive(
            row()
                .w_full()
                .h(42.0)
                .px(8.0)
                .gap(7.0)
                .radius(6.0)
                .center_y()
                .child(icon(glyph, 14.0).color(k.c.icon_muted).a11y_hidden())
                .child(
                    col()
                        .min_w(0.0)
                        .grow(1.0)
                        .gap(1.0)
                        .child(text(name).font(k.ty.ui).color(k.c.text_base).truncate())
                        .child(ui::caption(&child.detail, k).truncate_middle()),
                )
                .children(child.selected.then(|| selection(k))),
        )
        .fill(super::super::focus_fill(focused == Some(&choice), k))
        .key(&key)
        .role("button")
        .label(label)
        .description(format!("{} · {}", child.detail, child.path))
        .disabled(!child.available)
        .focusable(child.available)
        .focus_selected(child.selected)
        .focus_ring(1.0, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| activate(s, &choice));
    let item = match &child.branch {
        Some(branch) if !child.detail.contains(branch) => item.help(branch),
        _ => item,
    };
    if let Some(id) = &child.vm {
        crate::context::remote_checkout(item, id.clone(), key)
    } else {
        crate::context::worktree(item, project.to_owned(), child.path.clone(), key)
    }
}

fn selection(k: &Kit) -> El {
    icon(k.glyph.check_small, 12.0)
        .color(k.c.icon_accent)
        .a11y_hidden()
}
