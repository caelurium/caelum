use crate::{Workspace, checkouts, panels::Screen, ui};
use rune::{El, TextStyle, el, icon, row, text};
use rune_kit::{Kit, glyphs};

pub(crate) fn heading(s: &Workspace, k: &Kit) -> El {
    let base = row().center_y().min_w(0.0).shrink().gap(10.0);
    if let Some(l) = &s.live
        && l.panels.screen == Screen::Conversation
        && let Some(index) = l.app.selected
    {
        return session_heading(s, k, index, false);
    }
    let directory = s.live.as_ref().and_then(|l| {
        l.app
            .active_project
            .as_deref()
            .map(|p| l.app.checkout_directory(p))
    });
    let project =
        s.live
            .as_ref()
            .and_then(|l| match l.panels.screen {
                Screen::Remote => l
                    .app
                    .remote
                    .saved
                    .selected
                    .as_ref()
                    .and_then(|id| l.app.remote.saved.checkouts.get(id))
                    .and_then(|c| c.source.repository.rsplit('/').next()),
                Screen::Home => Some(l.app.home.draft.project.as_deref().map_or(
                    "General",
                    |path| {
                        l.app.native_checkout(path).map_or_else(
                            || checkouts::project_name(&l.app, path),
                            |vm| vm.source.repository.as_str(),
                        )
                    },
                )),
                Screen::Overview => None,
                _ => directory
                    .as_deref()
                    .and_then(|path| std::path::Path::new(path).file_name())
                    .and_then(|name| name.to_str()),
            })
            .unwrap_or("caelum");
    base.child(
        ui::caption(project, k)
            .max_w(160.0)
            .min_w(0.0)
            .truncate()
            .shrink(),
    )
    .child(text("/").font(k.ty.ui).color(k.c.text_faint))
    .child(
        text(s.title())
            .font(k.ty.ui_medium)
            .color(k.c.text_base)
            .truncate()
            .min_w(0.0)
            .shrink(),
    )
}

pub(crate) fn session_heading(s: &Workspace, k: &Kit, index: usize, split: bool) -> El {
    let base = row().center_y().min_w(0.0).shrink().gap(10.0);
    let Some(l) = &s.live else {
        return base;
    };
    let Some(session) = l.app.sessions.get(index) else {
        return base;
    };
    let path = &session.scope.project;
    let (project, ink) = if session.unbound {
        ("General".to_owned(), k.c.border_strong)
    } else {
        let name = checkouts::project_name(&l.app, l.app.group_path(path));
        let project = l
            .app
            .session_worktree(session)
            .map_or_else(|| name.to_owned(), |tree| format!("{name} / {tree}"));
        let ink = l.feed.project_ink(&l.app, path, k);
        (project, ink)
    };
    let parent_index = crate::subagents::parent_target(s, index);
    let project = parent_index
        .and_then(|p| l.app.sessions.get(p))
        .map(|parent| {
            let parent_title = parent
                .title
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or_else(|| parent.title.trim());
            if parent_title.is_empty() {
                "Subagent".to_owned()
            } else {
                format!("Subagent · {parent_title}")
            }
        })
        .unwrap_or(project);
    let session_title = session
        .title
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_else(|| session.title.trim());
    let provider_glyph = Some(
        icon(ui::provider_glyph(session.scope.provider), 14.0)
            .color(k.c.icon_muted)
            .a11y_hidden(),
    );
    let title_body = row()
        .center_y()
        .min_w(0.0)
        .shrink()
        .gap(6.0)
        .px(5.0)
        .py(3.0)
        .radius(5.0)
        .children(provider_glyph)
        .child(
            text(project)
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .max_w(140.0)
                .min_w(0.0)
                .truncate()
                .shrink(),
        )
        .child(text("/").font(k.ty.ui).color(k.c.text_faint))
        .child(
            text(session_title)
                .font(TextStyle::new(13.5, 550.0).lh(18.0))
                .color(k.c.text_base)
                .min_w(0.0)
                .shrink()
                .truncate(),
        )
        .children((!split).then(|| icon(&glyphs::CHEVRON_DOWN, 11.0).color(k.c.icon_muted)));
    let title = if let Some(editor) =
        crate::commands::rename::view(s, index, crate::commands::rename::Place::Heading, k)
    {
        editor
    } else {
        k.interactive(title_body)
            .key(if split {
                format!("split-heading-{index}")
            } else {
                "conversation-heading".to_owned()
            })
            .role("button")
            .label(format!("{session_title} · Timeline"))
            .help("Find a prompt or reply in this conversation")
            .focusable(true)
            .focus_ring(1.5, 0.0, k.c.border_focus)
            .on_press(move |s: &mut Workspace| {
                crate::commands::browse_turns(super::live_mut(s), index, None)
            })
    };
    base.children(crate::subagents::parent_back_button(s, k, index))
        .child(el().size(6.0, 6.0).radius(3.0).fill(ink))
        .child(title)
        .child(session_badges(s, k, index, split))
}

/// The heading's session actions and status, without the title the tab strip already shows.
pub(crate) fn session_badges(s: &Workspace, k: &Kit, index: usize, split: bool) -> El {
    let Some(l) = &s.live else {
        return row();
    };
    let Some(session) = l.app.sessions.get(index) else {
        return row();
    };
    let vm_permissions = (session.scope.provider == caelum_core::application::Provider::Codex
        && caelum_core::remote::native::checkout_id(&session.scope.project).is_some())
    .then_some(session.options.permissions)
    .flatten()
    .filter(|p| *p != caelum_core::application::CodexPermissions::Ask);
    let vm_badge = vm_permissions.map(|permissions| {
        let full = permissions == caelum_core::application::CodexPermissions::FullAccess;
        row()
            .key("session-vm-permissions")
            .center_y()
            .px(5.0)
            .py(1.0)
            .radius(4.0)
            .fill(if full {
                k.alpha(k.c.warning.fg, 0.14)
            } else {
                k.c.layer_02
            })
            .child(
                text(permissions.short_label())
                    .font(rune::TextStyle::new(10.5, 500.0))
                    .color(if full { k.c.warning.fg } else { k.c.text_muted }),
            )
    });
    let attach_btn = (!split && session.unbound).then(|| {
        let enabled = l.app.can_attach_to_project(index);
        ui::Button::new("Attach to project")
            .icon(&ui::FOLDER)
            .variant(rune_kit::ButtonVariant::GhostMuted)
            .disabled(!enabled)
            .on_press(move |s: &mut Workspace| {
                let l = super::live_mut(s);
                l.attach_menu = if l.attach_menu == Some(index) {
                    None
                } else {
                    Some(index)
                };
            })
            .build(k)
            .h(26.0)
            .px(8.0)
            .self_center()
            .key("attach-project")
            .help("Attach this general chat to a project or worktree")
    });
    row()
        .center_y()
        .gap(4.0)
        .children(vm_badge)
        .children(attach_btn)
        .children(super::approval_rules::trigger(l, index, k))
        .children(
            (!split)
                .then(|| super::attention::session_attention(s, k))
                .flatten(),
        )
}

/// Keep the timeline visually distinct from the open-thread switcher beside it.
pub(crate) fn browse_button(s: &Workspace, k: &Kit, index: usize) -> Option<El> {
    let l = s.live.as_ref()?;
    let session = l.app.sessions.get(index)?;
    let title = session
        .title
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_else(|| session.title.trim());
    Some(
        k.interactive(
            row()
                .size(24.0, 24.0)
                .center()
                .radius(6.0)
                .hover_group()
                .child(
                    icon(&ui::CLOCK, 14.0)
                        .color(k.c.icon_muted)
                        .group_color(k.c.icon_base)
                        .a11y_hidden(),
                ),
        )
        .key("conversation-heading")
        .role("button")
        .label(format!("{title} · Timeline"))
        .help("Find a prompt or reply in this conversation")
        .focusable(true)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .on_press(move |s: &mut Workspace| {
            crate::commands::browse_turns(super::live_mut(s), index, None)
        }),
    )
}
