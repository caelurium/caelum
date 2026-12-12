//! Session row actions shared by the sidebar button and a secondary press.

use super::{Anchor, Item, Menu, show};
use crate::{
    Workspace,
    commands::rename::Place,
    live::{live, live_mut},
    ui,
};
use rune::El;
use rune_kit::glyphs;

pub(crate) fn actions(el: El, index: usize, place: Place) -> El {
    el.on_secondary_press(move |s: &mut Workspace, at, _| {
        open(s, Anchor::Point(at), index, place);
    })
}

pub(crate) fn button(s: &mut Workspace, index: usize) {
    open(
        s,
        Anchor::Trigger {
            key: format!("session-actions-{index}"),
            menu: "session",
            label: "Session actions",
        },
        index,
        Place::Row,
    );
}

fn open(s: &mut Workspace, anchor: Anchor, index: usize, place: Place) {
    let session = &live(s).app.sessions[index];
    let archived = session.archived();
    let pinned = session.pinned;
    let unbound = session.unbound && !live(s).split.is_visible(live(s).window_width.get());
    let title = session.display_title().to_owned();
    let owner = session.key();
    let id = session.remote_id.clone();
    let archive_disabled = crate::live::archive_disabled(live(s), index);
    let mut menu = Menu::new();
    if !archived {
        menu = menu.item(
            Item::new(
                "pin",
                if pinned {
                    "Unpin session"
                } else {
                    "Pin session"
                },
            )
            .key("pin-session")
            .icon(&ui::PIN),
        );
    }
    if id.is_some() {
        menu = menu
            .item(
                Item::new("rename", "Rename session…")
                    .key("rename-session")
                    .icon(&ui::EDIT),
            )
            .item(
                Item::new("refresh", "Refresh session")
                    .key("refresh-history")
                    .icon(&ui::REFRESH)
                    .enabled(!session.loading() && !session.submitting()),
            );
    }
    if unbound {
        menu = menu.item(
            Item::new("attach", "Attach to project…")
                .key("attach-session-project")
                .icon(&ui::FOLDER)
                .enabled(live(s).app.can_attach_to_project(index)),
        );
    }
    if id.is_some() {
        menu = menu.separator();
    }
    let primary = live(s).app.selected == Some(index);
    if !archived
        && !session.archiving()
        && !session.deleting()
        && (!primary || live(s).panels.screen == crate::panels::Screen::Conversation)
    {
        menu = menu.split_actions(live(s), primary);
    }
    menu = menu.item(
        Item::new("copy", "Copy session title")
            .key("copy-session-title")
            .icon(&glyphs::COPY),
    );
    if id.is_some() {
        menu = menu
            .item(Item::new("id", "Copy session ID").key("copy-session-id"))
            .item(Item::new("export-md", "Export Markdown…").key("export-session-markdown"))
            .item(Item::new("export-json", "Export JSON…").key("export-session-json"));
    }
    menu = menu.separator().item(
        Item::new(
            "archive",
            if archived {
                "Restore session"
            } else {
                "Archive session"
            },
        )
        .key("archive-session")
        .icon(&ui::ARCHIVE)
        .enabled(!archive_disabled),
    );
    if archived {
        menu = menu.separator().item(
            Item::new("delete", "Delete session permanently")
                .key("delete-session")
                .icon(&ui::TRASH)
                .danger(true)
                .enabled(!archive_disabled),
        );
    }

    show(
        s,
        anchor,
        format!("session-actions-{index}"),
        menu,
        move |s, pick, tx| match pick {
            "pin" if !live(s).app.sessions[index].archived() => {
                live_mut(s).app.toggle_pin(index);
            }
            "copy" => tx.copy(title.clone()),
            "id" => tx.copy(id.unwrap_or_default()),
            "rename" if owner.is_some() && live(s).app.sessions[index].key() == owner => {
                crate::commands::rename::from_row(s, index, place, tx);
            }
            "export-md" | "export-json"
                if owner.is_some() && live(s).app.sessions[index].key() == owner =>
            {
                use caelum_core::application::ExportFormat;
                crate::commands::export(
                    s,
                    index,
                    if pick == "export-md" {
                        ExportFormat::Markdown
                    } else {
                        ExportFormat::Json
                    },
                    tx,
                );
            }
            "refresh"
                if live(s).app.sessions[index].remote_id.is_some()
                    && !live(s).app.sessions[index].loading()
                    && !live(s).app.sessions[index].submitting() =>
            {
                live_mut(s).app.refresh_session(index);
            }
            "attach"
                if !live(s).split.is_visible(live(s).window_width.get())
                    && live(s).app.sessions[index].unbound
                    && live(s).app.can_attach_to_project(index) =>
            {
                let l = live_mut(s);
                l.app.select(index);
                l.panels.screen = crate::panels::Screen::Conversation;
                l.attach_menu = Some(index);
            }
            "split-vertical" | "split-horizontal" => {
                let orientation = if pick == "split-vertical" {
                    crate::split::SplitOrientation::Vertical
                } else {
                    crate::split::SplitOrientation::Horizontal
                };
                if primary {
                    crate::palette::choose_split(s, orientation, tx);
                } else {
                    crate::split::open_session(s, index, orientation);
                }
            }
            "archive" if !crate::live::archive_disabled(live(s), index) => {
                live_mut(s).archive(index, !archived)
            }
            "delete" if archived && !crate::live::archive_disabled(live(s), index) => {
                live_mut(s).request_delete_session(index)
            }
            _ => {}
        },
    );
}
