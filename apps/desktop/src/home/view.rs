use super::attachments;
use crate::composer::chrome;
use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    on_key, ui,
};
use rune::{Color, El, SurfaceFit, TextStyle, col, el, icon, text, text_input};
use rune_kit::{ButtonVariant, Kit};

pub fn view(s: &Workspace, k: &Kit, reduced_motion: bool, layers: &mut Vec<El>) -> El {
    let l = live(s);
    let size = rune::memo::window_layout("main-pane").unwrap_or([0.0, 0.0, 1000.0, 900.0]);
    let compact = size[3] < 680.0;
    let background = el()
        .key("home-background")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(rune::color::hex(if k.dark { "#08090b" } else { "#f8f8f4" }).unwrap())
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
        .child(
            text("A little room to think")
                .key("home-heading")
                .font(TextStyle::new(if compact { 25.0 } else { 30.0 }, 500.0).lh(38.0))
                .color(k.c.text_base)
                .wrap(),
        )
        .child(composer(s, k, layers))
        .children((l.app.home.opening()).then(|| ui::caption("Opening project…", k)))
        .children(
            l.app
                .home
                .error
                .as_ref()
                .or(l.app.persistence_error())
                .or(l.app.error.as_ref())
                .map(|error| ui::caption(error, k).color(k.c.danger.fg).w_full()),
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
        .child(attachments::view(s, k))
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
            rune::row()
                .center_y()
                .gap(6.0)
                .children(crate::swarm::can_launch_any(s).then(|| {
                    let draft = l.home.editor.text.clone();
                    ui::Button::new("Swarm")
                        .icon(&crate::swarm::MARK)
                        .variant(ButtonVariant::Outline)
                        .on_press(move |s: &mut Workspace| {
                            crate::swarm::launch_for(s, None, Some(draft.clone()));
                        })
                        .build_composer_action(k)
                        .key("home-start-swarm")
                        .help("Start a swarm with this goal")
                }))
                .child(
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
                ),
        ));
    chrome::dock(s, k, ui::composer_surface(card, k), None, None, layers)
}
