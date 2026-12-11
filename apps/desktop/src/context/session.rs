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
    let unbound = session.unbound;
    let can_attach = unbound && live(s).app.can_attach_to_project(index);
    let title = session.title.clone();
    let owner = session.key();
    let id = session.remote_id.clone();
    let refresh_enabled = id.is_some() && !session.loading() && !session.submitting();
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
    menu = menu
        .item(
            Item::new("rename", "Rename session…")
                .key("rename-session")
                .icon(&ui::EDIT)
                .enabled(id.is_some()),
        )
        .item(
            Item::new("refresh", "Refresh session")
                .key("refresh-history")
                .icon(&ui::REFRESH)
                .enabled(refresh_enabled),
        );
    if unbound {
        menu = menu.item(
            Item::new("attach", "Attach to project…")
                .key("attach-session-project")
                .icon(&ui::FOLDER)
                .enabled(can_attach),
        );
    }
    menu = menu
        .separator()
        .item(
            Item::new("split-vertical", "Split vertical")
                .key("split-session-vertical")
                .icon(&rune_kit::shell::INSPECTOR),
        )
        .item(
            Item::new("split-horizontal", "Split horizontal")
                .key("split-session-horizontal")
                .icon(&rune_kit::shell::INSPECTOR),
        )
        .separator()
        .item(
            Item::new("copy", "Copy session title")
                .key("copy-session-title")
                .icon(&glyphs::COPY),
        )
        .item(
            Item::new("id", "Copy session ID")
                .key("copy-session-id")
                .enabled(id.is_some()),
        )
        .item(
            Item::new("export-md", "Export Markdown…")
                .key("export-session-markdown")
                .enabled(id.is_some()),
        )
        .item(
            Item::new("export-json", "Export JSON…")
                .key("export-session-json")
                .enabled(id.is_some()),
        )
        .separator()
        .item(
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
                .icon(&glyphs::CLOSE)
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
                if live(s).app.sessions[index].unbound
                    && live(s).app.can_attach_to_project(index) =>
            {
                let l = live_mut(s);
                l.app.select(index);
                l.panels.screen = crate::panels::Screen::Conversation;
                l.attach_menu = Some(index);
            }
            "split-vertical" => {
                crate::split::open_session(s, index, crate::split::SplitOrientation::Vertical);
            }
            "split-horizontal" => {
                crate::split::open_session(s, index, crate::split::SplitOrientation::Horizontal);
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
