use super::attachments;
use crate::composer::chrome;
use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    on_key, panels,
    select::Select,
    ui,
};
use rune::{Color, El, SurfaceFit, TextStyle, col, el, icon, text_input};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

pub fn view(s: &Workspace, k: &Kit, reduced_motion: bool, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let size = rune::memo::window_layout("main-pane").unwrap_or([0.0, 0.0, 1000.0, 900.0]);
    let compact = size[3] < 680.0;
    let background = el()
        .key("home-background")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(k.c.bg_base)
        .a11y_hidden();
    let background = if let Some(artwork) = &l.home.background {
        let image = if k.dark {
            &artwork.dark
        } else {
            &artwork.light
        };
        background.pixels_fit(image.pixels(), SurfaceFit::Fill)
    } else {
        background
    };
    let is_default = l
        .home
        .background
        .as_ref()
        .is_none_or(|artwork| artwork.id == super::backgrounds::DEFAULT);
    let background = background.children(
        (is_default && k.dark && l.panels.overlay().is_none())
            .then(|| super::art::view(reduced_motion)),
    );
    let content = col()
        .key("home-content")
        .w_full()
        .max_w(688.0)
        .px(if size[2] < 540.0 { 20.0 } else { 24.0 })
        .gap(22.0)
        .items_center()
        .child(
            icon(&crate::ORBIT, if compact { 32.0 } else { 42.0 })
                .color(k.c.text_base)
                .a11y_hidden(),
        )
        .child(composer(s, k, layers))
        .children(crate::starters::home(s, k))
        .children(
            l.app
                .home
                .opening()
                .then(|| ui::busy_text("Opening project…", k.ty.small, k).role("status")),
        )
        .children(
            l.app
                .home
                .error
                .as_ref()
                .or(l.app.persistence_error())
                .or(l.app.error.as_ref())
                .map(|error| ui::notice("Workspace error", error, k).role("alert")),
        );
    let scrim = if is_default {
        k.dark.then(|| {
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .gradient(Color::BLACK.alpha(0.06), Color::BLACK.alpha(0.55))
                .a11y_hidden()
        })
    } else if k.dark {
        Some(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .gradient(Color::BLACK.alpha(0.28), Color::BLACK.alpha(0.62))
                .a11y_hidden(),
        )
    } else {
        Some(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .gradient(k.alpha(k.c.bg_base, 0.36), k.alpha(k.c.bg_base, 0.62))
                .a11y_hidden(),
        )
    };
    col()
        .key("home")
        .w_full()
        .h_full()
        .min_h(0.0)
        .clip_rounded(0.0)
        .child(background)
        .children(scrim)
        .child(
            col()
                .key("home-scroll")
                .w_full()
                .h_full()
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .scroll_bar(k)
                .child(
                    col()
                        .w_full()
                        .min_h(size[3])
                        .py(32.0)
                        .items_center()
                        .justify_center()
                        .child(content),
                ),
        )
}

fn destination(s: &Workspace, k: &Kit) -> El {
    let l = live(s);
    let app = &l.app;
    let path = app.home.draft.project.as_deref();
    let mut name = "General".to_owned();
    if let Some(path) = path {
        let root = app.group_path(path);
        let project = crate::checkouts::project_name(app, root);
        name = if app
            .native_checkout(path)
            .is_some_and(|checkout| checkout.ssh_machine_id().is_some())
        {
            let folder = app
                .native_checkout(path)
                .and_then(|checkout| checkout.personal_folder())
                .filter(|folder| !folder.is_empty() && *folder != project);
            folder.map_or_else(
                || project.to_owned(),
                |folder| format!("{project} / {folder}"),
            )
        } else if root == path {
            if project.is_empty() { path } else { project }.to_owned()
        } else {
            let checkout = app.managed_worktrees(root).find(|t| t.project.path == path);
            let checkout = checkout.map_or_else(
                || crate::checkouts::project_name(app, path),
                crate::checkouts::name,
            );
            format!("{project} / {checkout}")
        };
        if !app.checkout_available(path) {
            name = format!("Unavailable: {name}");
        }
    }
    Select::new::<&str>("home-destination", &[])
        .label("Session destination")
        .current(Some(&name))
        .open(crate::palette::destinations::shown(l))
        .on_toggle(panels::open_launcher)
        .trigger(k)
        .self_start()
        .help(path.unwrap_or("General (no project)"))
}

fn composer(s: &Workspace, k: &Kit, layers: &mut Vec<El>) -> El {
    crate::completion::overlay(s, k, layers);
    let l = live(s);
    let position = l.home.position.clone();
    let mounted = l.home.mounted;
    let input = text_input(&l.home.editor, TextStyle::new(14.0, 400.0).lh(23.0))
        .label("Home message")
        .placeholder("Describe a task or ask a question…", k.c.text_muted)
        .help("Enter to start a new session · Shift+Enter for a new line")
        .color(k.c.text_base)
        .selection_color(k.selection())
        .w_full()
        .edit_menu_changed(
            "home-draft",
            |s| Some(&mut live_mut(s).home.editor),
            super::changed,
        )
        .on_input_key(on_key)
        .on_submit(super::send)
        .on_input_paste(|s: &mut Workspace, content, _| {
            let Some(image) = content.image() else {
                return false;
            };
            live_mut(s)
                .app
                .home_attach_image("Pasted image.png".into(), image.png().to_vec());
            true
        })
        .on_drop_files(|s: &mut Workspace, paths, _| attachments::drop_files(s, paths));
    let card = col()
        .key("home-composer")
        .role("form")
        .label("Start a new session")
        .w_full()
        .gap(10.0)
        .child(destination(s, k))
        .children(
            (l.app.home.attaching > 0 || !l.app.home.draft.attachments.is_empty())
                .then(|| attachments::view(s, k)),
        )
        .child(
            rune::auto_grow(input, 2, 8)
                .key("home-editor")
                .min_h(48.0)
                .max_h(184.0)
                .px(4.0)
                .py(4.0)
                .on_scroll_offset(move |at| {
                    if mounted {
                        position.set(at);
                    }
                }),
        )
        .child(chrome::toolbar(
            s,
            k,
            ui::Button::new("Send")
                .icon(&crate::SEND)
                .variant(ButtonVariant::Contrast)
                .disabled(
                    !crate::remote::native::ready(l)
                        || l.app.home.opening()
                        || l.app.home.attaching > 0
                        || (l.home.editor.text.trim().is_empty()
                            && l.app.home.draft.attachments.is_empty()),
                )
                .on_press_tx(super::send)
                .build_composer_action(k)
                .key("home-send")
                .label("Start session"),
        ));
    chrome::dock(s, k, ui::composer_surface(card, k), None, None, layers)
}
