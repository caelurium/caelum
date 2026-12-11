use super::attachments;
use crate::composer::chrome;
use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    on_key,
    select::Select,
    ui,
};
use rune::{Color, El, Shape, SurfaceFit, TextStyle, canvas, col, el, text_input};
use rune_kit::{ButtonVariant, Kit, ScrollBar};

pub(crate) fn wordmark(k: &Kit, scale: f32) -> El {
    // One outline per letter on a nine-unit grid, with reverse contours for the counters.
    const CAELUM: &str = "
        M9 18H47V29H11V54H47V65H9V56H0V27H9Z
        M57 18H95V27H104V65H66V56H57V45H66V36H93V29H57Z M68 47V54H93V47Z
        M123 18H152V27H161V47H125V54H161V65H123V56H114V27H123Z M125 29V36H150V29Z
        M171 0H191V54H200V65H189V56H180V11H171Z
        M210 18H221V54H246V18H257V65H219V56H210Z
        M267 18H296V27H303V18H323V27H332V65H321V29H305V65H294V29H278V65H267Z";
    let shape = Shape::new()
        .view_box(332.0, 65.0)
        .fill_svg(CAELUM, k.c.text_base);
    canvas(shape)
        .size(332.0 * scale, 65.0 * scale)
        .label("Caelum")
}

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
        .gap(if compact { 14.0 } else { 18.0 })
        .items_center()
        .child(wordmark(k, if compact { 0.4 } else { 0.5 }).key("home-wordmark"))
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
    let (top, bottom) = if is_default && k.dark {
        (Color::BLACK.alpha(0.18), Color::BLACK.alpha(0.65))
    } else if k.dark {
        (Color::BLACK.alpha(0.28), Color::BLACK.alpha(0.62))
    } else {
        (k.alpha(k.c.bg_base, 0.36), k.alpha(k.c.bg_base, 0.62))
    };
    col()
        .key("home")
        .w_full()
        .h_full()
        .min_h(0.0)
        .clip_rounded(0.0)
        .child(background)
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .gradient(top, bottom)
                .a11y_hidden(),
        )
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
        name = crate::checkouts::checkout_label(app, path);
        if !app.checkout_available(path) {
            name = format!("Unavailable: {name}");
        }
    }
    Select::new::<&str>("home-destination", &[])
        .label("Session destination")
        .current(Some(&name))
        .open(crate::palette::destinations::picker_shown(l))
        .on_toggle(super::destination_picker)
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
        .placeholder(
            if l.app.home_provider() == caelum_core::application::Provider::OpenCode {
                "Ask anything or use $ for skills…"
            } else {
                "Ask anything…"
            },
            k.c.text_muted,
        )
        .description("Enter to start a new session · Shift+Enter for a new line")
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
        .gap(6.0)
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
                .label("Start session")
                .help("Start session · Enter\nShift+Enter for a new line"),
            None,
        ));
    chrome::dock(s, k, ui::composer_surface(card, k), None, layers)
}
