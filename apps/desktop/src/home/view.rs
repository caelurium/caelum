use super::attachments;
use crate::composer::chrome;
use crate::{
    Workspace,
    context::EditMenu,
    live::{live, live_mut},
    on_key, ui,
};
use rune::{Color, El, Shape, SurfaceFit, TextStyle, canvas, col, el, icon, row, text, text_input};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};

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

pub fn view(
    s: &Workspace,
    k: &Kit,
    sidebar_open: bool,
    inspector_open: bool,
    reduced_motion: bool,
    layers: &mut Vec<El>,
) -> El {
    let l = live(s);
    let size = rune::memo::window_layout("main-pane").unwrap_or([0.0, 0.0, 1000.0, 900.0]);
    let compact = size[3] < 680.0;
    let inset = 8.0;
    let radius = k.radius.lg + 2.0;
    let background = el()
        .key("home-background")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(k.c.bg_base)
        .a11y_hidden();
    let id = super::backgrounds::normalized(&l.app.preferences.home_background);
    let is_default = id == super::backgrounds::DEFAULT;
    let dark = is_default && k.dark;
    let background = {
        // Only the default preset has separate light and dark artwork.
        let mut cached = l.home.background.borrow_mut();
        if cached
            .as_ref()
            .is_some_and(|b| b.id != id || b.dark != dark)
        {
            cached.take();
        }
        let art = cached.get_or_insert_with(|| super::Background {
            id,
            dark,
            image: l.media.home_background(id, dark),
        });
        background.pixels_fit(art.image.pixels(), SurfaceFit::Fill)
    };
    let background = background.children(
        (is_default
            && k.dark
            && (l.panels.overlay().is_none() || crate::palette::destinations::picker_shown(l)))
        .then(|| super::art::view(reduced_motion)),
    );
    let content = col()
        .key("home-content")
        .w_full()
        .max_w(688.0)
        .px(if size[2] < 540.0 { 20.0 } else { 24.0 })
        .gap(if compact { 14.0 } else { 18.0 })
        .items_center()
        .child(
            col()
                .w_full()
                .items_center()
                .gap(if compact { 6. } else { 8. })
                .child(wordmark(k, if compact { 0.4 } else { 0.5 }).key("home-wordmark"))
                .child(
                    row()
                        .w_full()
                        .justify_center()
                        .child(destination(s, k, reduced_motion)),
                ),
        )
        .child(composer(s, k, layers))
        // Keep a line for actions even after the first keystroke dismisses them.
        .child(row().w_full().min_h(28.).center().children(starter(s, k)))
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
    let canvas = col()
        .key("home-canvas")
        .w_full()
        .h_full()
        .min_h(0.0)
        .radius(radius)
        .continuous_corners()
        .clip_rounded(radius)
        .child(background)
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .gradient(top, bottom)
                .a11y_hidden(),
        )
        .child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radius(radius)
                .continuous_corners()
                .border(1.0, k.c.border_weak)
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
                        .min_h((size[3] - inset).max(0.0))
                        .py(32.0)
                        .items_center()
                        .justify_center()
                        .child(content),
                ),
        );
    col()
        .key("home")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(k.c.bg_deep)
        .pl(if sidebar_open { 0.0 } else { inset })
        .pr(if inspector_open { 0.0 } else { inset })
        .pb(inset)
        .child(canvas)
}

fn starter(s: &Workspace, k: &Kit) -> Option<El> {
    let app = &live(s).app;
    if app.home.opening() {
        return Some(ui::busy_text("Opening project…", k.ty.small, k).role("status"));
    }
    if app.home.draft.project.is_none() && app.projects.is_empty() {
        return Some(
            ui::Button::new("Open folder…")
                .icon(&ui::FOLDER)
                .on_press_tx(super::open_project)
                .build(k)
                .key("home-open-folder")
                .h(28.)
                .px(10.)
                .fill(k.c.layer_01)
                .border(1., k.c.border_base),
        );
    }
    crate::starters::home(s, k)
}

fn destination(s: &Workspace, k: &Kit, reduced_motion: bool) -> El {
    let l = live(s);
    let app = &l.app;
    let path = app.home.draft.project.as_deref();
    let mut name = "No project".to_owned();
    let available = path.is_some_and(|p| app.checkout_available(p));
    if let Some(path) = path {
        name = crate::checkouts::checkout_label(app, path);
        if !available {
            name = format!("Unavailable: {name}");
        }
    }
    let open = crate::palette::destinations::picker_shown(l);
    k.interactive_with(
        row()
            .center_y()
            .h(30.)
            .px(10.)
            .gap(5.)
            .radius(k.radius.md)
            .clip_rounded(k.radius.md)
            .hover_group_pointer()
            .min_w(0.)
            .shrink(),
        k.c.text_base.alpha(0.08),
        k.c.pressed,
    )
    .role("button")
    .focusable(true)
    .focus_ring(1.5, -1.5, k.c.border_focus)
    .key("home-destination-trigger")
    .label("Choose a project")
    .a11y_value(path.map_or("General", |_| name.as_str()))
    .help(path.unwrap_or("General · Choose a project"))
    .expanded(open)
    .on_hover_change(|s: &mut Workspace, inside, _| live_mut(s).home.destination_hovered = inside)
    .on_press(super::destination_picker)
    .children(
        (l.home.destination_hovered && !open && !reduced_motion).then(|| {
            let ink = k.c.text_base;
            el().key("home-destination-shimmer")
                .absolute(0., 0.)
                .w_frac(0.5)
                .h_full()
                .linear_gradient(
                    1.85,
                    [
                        (0., ink.alpha(0.)),
                        (0.5, ink.alpha(if k.dark { 0.15 } else { 0.09 })),
                        (1., ink.alpha(0.)),
                    ],
                )
                .looping(
                    rune::LoopSpec::slide(0.8, [-1., 0.], [2., 0.]).easing(rune::Easing::LINEAR),
                )
                .loop_times(1)
                .a11y_hidden()
        }),
    )
    .children(available.then(|| {
        text("Working in")
            .font(k.ty.body)
            .color(k.c.text_muted)
            .group_color(k.c.text_base)
    }))
    .child(
        text(name)
            .font(k.ty.body_medium)
            .color(k.c.text_base)
            .min_w(0.)
            .shrink()
            .truncate_middle(),
    )
    .child(
        icon(
            if open {
                &glyphs::CHEVRON_UP
            } else {
                &glyphs::CHEVRON_DOWN
            },
            16.,
        )
        .color(k.c.icon_base)
        .a11y_hidden(),
    )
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
                        || crate::composer::voice::busy(l)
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
