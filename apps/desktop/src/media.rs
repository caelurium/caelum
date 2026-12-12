use crate::ui::Button;
use crate::{
    Workspace,
    live::{live, live_mut},
    ui,
};
use caelum_core::application::{Attachment, Task, presentation::Media};
use rune::{El, Image, ImageCache, SurfaceFit, Waker, col, row};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_DECODED_ENTRIES: usize = 32;
const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
const MAX_HASH_CACHE: usize = 64;

type Decoded = HashMap<blake3::Hash, (u64, Option<Result<Image, String>>)>;

fn sample_signature(bytes: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    bytes.len().hash(&mut hasher);
    let head = bytes.len().min(64);
    bytes[..head].hash(&mut hasher);
    if bytes.len() > 128 {
        let mid = bytes.len() / 2;
        bytes[mid - 32..mid + 32].hash(&mut hasher);
    }
    if bytes.len() > 64 {
        bytes[bytes.len() - 64..].hash(&mut hasher);
    }
    hasher.finish()
}

fn decoded_bytes(entry: &Option<Result<Image, String>>) -> usize {
    entry
        .as_ref()
        .and_then(|res| res.as_ref().ok())
        .and_then(|img| img.size())
        .map_or(0, |[w, h]| (w as usize) * (h as usize) * 4)
}

pub struct State {
    cache: Arc<ImageCache>,
    thumbnails: RefCell<HashMap<(&'static str, bool), Image>>,
    decoded: Arc<Mutex<Decoded>>,
    hashes: RefCell<HashMap<(usize, usize, u64), blake3::Hash>>,
    changed: Arc<AtomicBool>,
    wake: Waker,
}

pub(crate) struct Preview {
    pub project: String,
    pub media: Media,
    pub viewport: Viewport,
}

impl Preview {
    pub(crate) fn new(project: String, media: Media) -> Self {
        Self {
            project,
            media,
            viewport: Viewport::default(),
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct Viewport(Rc<ViewportState>);

#[derive(Default)]
struct ViewportState {
    zoom: Cell<Option<f32>>,
    offset: Cell<[f32; 2]>,
    drag_start: Cell<Option<[f32; 2]>>,
    source_visible: Cell<bool>,
}
impl Default for State {
    fn default() -> Self {
        Self::new(Arc::new(|| {}))
    }
}
impl State {
    pub fn new(wake: Waker) -> Self {
        let changed = Arc::new(AtomicBool::new(false));
        let decoded = changed.clone();
        let redraw = wake.clone();
        Self {
            cache: Arc::new(ImageCache::new(Arc::new(move || {
                decoded.store(true, Ordering::Release);
                redraw();
            }))),
            thumbnails: Default::default(),
            decoded: Default::default(),
            hashes: Default::default(),
            changed,
            wake,
        }
    }
    pub fn poll(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
    pub(crate) fn home_background(&self, id: &str, dark: bool) -> Image {
        self.cache.load(crate::home::backgrounds::bytes(id, dark))
    }
    pub(crate) fn home_thumbnail(
        &self,
        preset: &crate::home::backgrounds::Preset,
        dark: bool,
    ) -> Image {
        use crate::home::backgrounds;
        let dark_default = dark && preset.id == backgrounds::DEFAULT;
        self.thumbnails
            .borrow_mut()
            .entry((preset.id, dark_default))
            .or_insert_with(|| {
                self.cache.load(if dark_default {
                    backgrounds::DEFAULT_DARK_THUMBNAIL
                } else {
                    preset.thumbnail
                })
            })
            .clone()
    }
    fn hash_data(&self, data: &str) -> blake3::Hash {
        let bytes = data.as_bytes();
        let key = (
            bytes.as_ptr() as usize,
            bytes.len(),
            sample_signature(bytes),
        );
        if let Some(&id) = self.hashes.borrow().get(&key) {
            return id;
        }
        let id = blake3::hash(bytes);
        let mut hashes = self.hashes.borrow_mut();
        if hashes.len() >= MAX_HASH_CACHE {
            hashes.clear();
        }
        hashes.insert(key, id);
        id
    }
    fn image(&self, data: &str, fixture: bool) -> Result<Option<Image>, String> {
        self.cached(self.hash_data(data), data, fixture, |cache, data| {
            Attachment::image_bytes(data)
                .ok_or_else(|| "Unsupported image".into())
                .map(|(mime, bytes)| cache.load_mime(bytes, &mime, 900.0, 2.0))
        })
    }

    fn cached(
        &self,
        id: blake3::Hash,
        data: &str,
        fixture: bool,
        decode: impl FnOnce(&ImageCache, &str) -> Result<Image, String> + Send + 'static,
    ) -> Result<Option<Image>, String> {
        let generation = rune::runtime::commit_generation();
        let mut decoded = self.decoded.lock().unwrap();
        if let Some((used, result)) = decoded.get_mut(&id) {
            *used = generation;
            return result.clone().transpose();
        }

        let mut total_bytes: usize = decoded.values().map(|(_, res)| decoded_bytes(res)).sum();
        while decoded.len() >= MAX_DECODED_ENTRIES
            || (total_bytes >= MAX_DECODED_BYTES && !decoded.is_empty())
        {
            let Some(oldest) = decoded
                .iter()
                .min_by_key(|(_, (used, _))| used)
                .map(|(id, _)| *id)
            else {
                break;
            };
            if let Some((_, evicted)) = decoded.remove(&oldest) {
                total_bytes = total_bytes.saturating_sub(decoded_bytes(&evicted));
            }
        }
        decoded.insert(id, (generation, None));
        drop(decoded);
        let cache = self.cache.clone();
        let target = self.decoded.clone();
        let changed = self.changed.clone();
        let wake = self.wake.clone();
        let data = data.to_owned();
        let load = move || {
            let result = decode(&cache, &data);
            if let Some((_, value)) = target.lock().unwrap().get_mut(&id) {
                *value = Some(result);
            }
            changed.store(true, Ordering::Release);
            wake();
        };
        if fixture {
            load();
            self.decoded.lock().unwrap()[&id].1.clone().transpose()
        } else {
            std::thread::spawn(load);
            Ok(None)
        }
    }
}

pub(crate) fn review_image(
    s: &Workspace,
    project: &str,
    source: &str,
    request: caelum_core::github::ReviewImage,
) -> Option<Image> {
    let l = live(s);
    let image = if l.fixture {
        let image = l.media.image(data(s, project, source)?, true).ok()??;
        image.wait().ok()?;
        image
    } else {
        l.media
            .cached(
                blake3::hash(source.as_bytes()),
                source,
                false,
                move |cache, _| {
                    request
                        .fetch()
                        .map(|bytes| cache.load_scaled(bytes, 720., 2.))
                        .ok_or_else(|| "Image unavailable".into())
                },
            )
            .ok()??
    };
    (image.is_ready() && image.error().is_none()).then_some(image)
}

fn data<'a>(s: &'a Workspace, project: &str, source: &'a str) -> Option<&'a str> {
    if source.starts_with("data:image/") {
        Some(source)
    } else {
        live(s)
            .app
            .services
            .images
            .get(&(project.into(), source.into()))
            .map(String::as_str)
    }
}
pub fn request(s: &mut Workspace, index: usize, positions: &[usize]) -> bool {
    let l = s.live.as_mut().unwrap();
    let mut changed = false;
    let project = l.app.sessions[index].scope.project.clone();
    let sources: Vec<_> = positions
        .iter()
        .filter_map(|i| l.app.sessions[index].conversation.entries.get(*i))
        .flat_map(|e| e.media.iter().map(|m| m.source.clone()))
        .collect();
    for source in sources {
        let task = Task::Image {
            project: project.clone(),
            source: source.clone(),
        };
        if !source.starts_with("data:")
            && !l
                .app
                .services
                .images
                .contains_key(&(project.clone(), source))
            && !l.app.services.busy(&task)
            && l.app.services.error(&task).is_none()
        {
            l.app.task(task);
            changed = true;
        }
    }
    changed
}
pub fn thumbnail(s: &Workspace, k: &Kit, project: &str, media: &Media, trigger: String) -> El {
    let Some(data) = data(s, project, &media.source) else {
        let task = Task::Image {
            project: project.into(),
            source: media.source.clone(),
        };
        return Button::new(if live(s).app.services.error(&task).is_some() {
            "Retry image"
        } else {
            "Loading image…"
        })
        .disabled(live(s).app.services.busy(&task))
        .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
        .build(k)
        .key(trigger);
    };
    let image = match live(s).media.image(data, live(s).fixture) {
        Ok(Some(image)) => image,
        Ok(None) => return ui::skeleton("Loading image", 2, k).key(trigger),
        Err(error) => return ui::notice("Image unavailable", &error, k).key(trigger),
    };
    if live(s).fixture {
        let _ = image.wait();
    }
    if let Some(error) = image.error() {
        return ui::caption(error.to_string(), k).key(trigger);
    }
    let owner = project.to_owned();
    let media = Media {
        name: media.name.clone(),
        source: data.to_owned(),
    };
    rune::el()
        .w_full()
        .h(170.0)
        .max_w(420.0)
        .radius(8.0)
        .fill(ui::tonal_fill(k))
        .clip_rounded(8.0)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .child(
            rune::el()
                .w_full()
                .h_full()
                .pixels_fit(image.pixels(), SurfaceFit::Fit)
                .label(&media.name)
                .role("img"),
        )
        .label(format!("Inspect {}", media.name))
        .key(trigger.clone())
        .role("button")
        .focusable(true)
        .on_press(move |s: &mut Workspace| {
            let l = live_mut(s);
            crate::panels::visit(l, crate::panels::Placement::Detail, |p| {
                p.open_image(owner.clone(), media.clone())
            });
            l.panels.return_focus_to(trigger.clone());
        })
}
pub fn attachment_thumbnail(s: &Workspace, k: &Kit, attachment: &Attachment) -> El {
    let image = match live(s).media.image(&attachment.content, live(s).fixture) {
        Ok(Some(image)) => image,
        Ok(None) => {
            return ui::caption("…", k)
                .label("Loading image preview")
                .size(22.0, 22.0);
        }
        Err(error) => {
            return ui::caption("!", k)
                .color(k.c.danger.fg)
                .label("Image preview unavailable")
                .help(error)
                .size(22.0, 22.0);
        }
    };
    if live(s).fixture {
        let _ = image.wait();
    }
    if !image.is_ready() {
        return ui::caption("…", k)
            .label("Loading image preview")
            .size(22.0, 22.0);
    }
    if let Some(error) = image.error() {
        return ui::caption("!", k)
            .color(k.c.danger.fg)
            .label("Image preview unavailable")
            .help(error.to_string())
            .size(22.0, 22.0);
    }
    rune::el()
        .size(22.0, 22.0)
        .radius(3.0)
        .pixels_fit(image.pixels(), SurfaceFit::Fit)
        .label(&attachment.path)
        .role("img")
}

pub(crate) fn view(
    s: &Workspace,
    k: &Kit,
    project: &str,
    name: &str,
    source: &str,
    viewport: &Viewport,
) -> El {
    let Some(data) = data(s, project, source) else {
        return ui::caption("Image unavailable", k);
    };
    let image = match live(s).media.image(data, live(s).fixture) {
        Ok(Some(image)) => image,
        Ok(None) => return ui::skeleton("Loading image", 3, k),
        Err(error) => return ui::notice("Image unavailable", &error, k),
    };
    if live(s).fixture {
        let _ = image.wait();
    }
    if !image.is_ready() {
        return ui::skeleton("Loading image", 3, k);
    }
    if let Some(error) = image.error() {
        return ui::notice("Image unavailable", &error.to_string(), k);
    }
    Picture::new(name, image, viewport.clone(), 1.0, None).view(k, false)
}

#[derive(Clone)]
pub(crate) struct Picture {
    pub(crate) name: String,
    image: Image,
    viewport: Viewport,
    scale: f32,
    source: Option<Rc<str>>,
}

impl Picture {
    pub(crate) fn new(
        name: &str,
        image: Image,
        viewport: Viewport,
        scale: f32,
        source: Option<Rc<str>>,
    ) -> Self {
        Self {
            name: name.into(),
            image,
            viewport,
            scale,
            source,
        }
    }

    pub(crate) fn expand(&self, s: &mut Workspace, trigger: String) {
        let l = live_mut(s);
        l.panels.open_expanded_media(self.clone());
        crate::panels::open_page(l, crate::panels::Screen::ExpandedMedia);
        l.panels.return_focus_to(trigger);
    }

    pub(crate) fn view(&self, k: &Kit, expanded: bool) -> El {
        let Self {
            name,
            image,
            viewport,
            scale,
            source,
        } = self;
        let [px_w, px_h] = image.size().unwrap_or([640, 400]);
        let (width, height) = (px_w as f32 / scale, px_h as f32 / scale);
        let canvas = rune::memo::window_layout("image-canvas").unwrap_or([0.0, 0.0, 640.0, 340.0]);
        let inner_w = (canvas[2] - 24.0).max(1.0);
        let inner_h = (canvas[3] - 24.0).max(1.0);
        let fit = (inner_w / width).min(inner_h / height).min(1.0);
        let zoom = viewport.0.zoom.get().unwrap_or(fit);
        let mut tools = row().center_y().gap(4.0);
        if let Some(source) = source {
            let toggle = viewport.clone();
            let show = !viewport.0.source_visible.get();
            tools = tools.child(
                Button::new(if show { "Source" } else { "Rendered" })
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |_: &mut Workspace| toggle.0.source_visible.set(show))
                    .build(k)
                    .px(6.0)
                    .h(26.0)
                    .key("media-source-toggle"),
            );
            let copy = source.clone();
            tools = tools.child(
                crate::quiet_button(&glyphs::COPY, "Copy diagram source")
                    .on_press_tx(move |_: &mut Workspace, tx| tx.copy(copy.to_string()))
                    .build(k),
            );
        }
        let copy_image = image.clone();
        tools = tools.child(
            crate::quiet_button(&glyphs::FILE_IMAGE, "Copy image")
                .on_press_tx(move |_: &mut Workspace, tx| tx.copy_image(&copy_image))
                .build(k),
        );
        if !expanded {
            let picture = self.clone();
            tools = tools.child(
                Button::new("Expand")
                    .variant(ButtonVariant::Neutral)
                    .on_press(move |s| picture.expand(s, "media-expand".into()))
                    .build(k)
                    .key("media-expand")
                    .h(26.0)
                    .px(8.0),
            );
        }
        if viewport.0.source_visible.get()
            && let Some(source) = source
        {
            return col()
                .w_full()
                .h_full()
                .min_h(0.0)
                .gap(8.0)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .px(6.0)
                        .py(4.0)
                        .radius(8.0)
                        .fill(k.c.layer_01)
                        .child(tools),
                )
                .child(
                    col()
                        .w_full()
                        .min_h(0.0)
                        .grow(1.0)
                        .padding(12.0)
                        .radius(8.0)
                        .fill(k.c.layer_01)
                        .border(1.0, k.c.border_base)
                        .clip_rounded(8.0)
                        .scroll_xy()
                        .child(
                            rune::text(source.as_ref())
                                .font(k.ty.mono)
                                .color(k.c.text_base)
                                .selectable(true),
                        )
                        .scroll_bar(k),
                );
        }
        let mut zoom_controls = row().center_y().gap(2.0);
        for (name, label, value) in [
            ("Fit", "Fit", None),
            ("Actual size", "Actual size", Some(1.0)),
            ("−", "Zoom out", Some((zoom / 1.4).max(fit.min(0.1)))),
            ("+", "Zoom in", Some((zoom * 1.4).min(8.0))),
        ] {
            let viewport = viewport.clone();
            zoom_controls = zoom_controls.child(
                Button::new(name)
                    .variant(ButtonVariant::GhostMuted)
                    .on_press(move |_: &mut Workspace| viewport.0.zoom.set(value))
                    .build(k)
                    .px(7.0)
                    .h(26.0)
                    .label(label),
            );
        }
        let status = ui::caption(format!("{:.0}%", zoom * 100.0), k)
            .px(4.0)
            .help(format!("{px_w} × {px_h} pixels"))
            .role("status");
        let bar = if expanded {
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .px(8.0)
                .py(5.0)
                .radius(8.0)
                .fill(k.c.layer_01)
                .child(zoom_controls)
                .child(status)
                .child(rune::el().grow(1.0))
                .child(tools)
        } else {
            col()
                .w_full()
                .gap(4.0)
                .px(8.0)
                .py(5.0)
                .radius(8.0)
                .fill(k.c.layer_01)
                .child(
                    row()
                        .w_full()
                        .center_y()
                        .gap(4.0)
                        .child(zoom_controls)
                        .child(rune::el().grow(1.0))
                        .child(status),
                )
                .child(tools.w_full())
        };
        let scroll = viewport.clone();
        let drag_viewport = viewport.clone();
        let keyboard = viewport.clone();
        let picture = rune::el()
            .size(width * zoom, height * zoom)
            .pixels(image.pixels())
            .label(name)
            .role("img");
        col()
            .w_full()
            .h_full()
            .min_h(0.0)
            .gap(8.0)
            .child(bar)
            .child(
                col()
                    .key("image-canvas")
                    .label(format!("{name} canvas"))
                    .help("Drag or use the arrow keys to pan")
                    .focusable(true)
                    .focus_ring(1.5, -1.5, k.c.border_focus)
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .padding(12.0)
                    .radius(8.0)
                    .fill(k.c.layer_01)
                    .border(1.0, k.c.border_base)
                    .clip_rounded(8.0)
                    .scroll_xy()
                    .on_scroll_offset(move |pos| scroll.0.offset.set(pos.offset))
                    .on_key(move |_: &mut Workspace, ev, tx| {
                        let (dx, dy) = match ev.key {
                            rune::Key::Left => (-48.0, 0.0),
                            rune::Key::Right => (48.0, 0.0),
                            rune::Key::Up => (0.0, -48.0),
                            rune::Key::Down => (0.0, 48.0),
                            _ => return false,
                        };
                        let [x, y] = keyboard.0.offset.get();
                        tx.scroll_to("image-canvas", (x + dx).max(0.0), (y + dy).max(0.0));
                        true
                    })
                    .on_drag(move |_: &mut Workspace, drag, tx| {
                        let state = &drag_viewport.0;
                        if drag.phase == rune::Phase::Down {
                            state.drag_start.set(Some(state.offset.get()));
                        }
                        let Some(start) = state.drag_start.get() else {
                            return;
                        };
                        let at = if drag.cancelled() {
                            start
                        } else {
                            [(start[0] - drag.dx).max(0.0), (start[1] - drag.dy).max(0.0)]
                        };
                        if drag.phase == rune::Phase::Up || drag.cancelled() {
                            state.drag_start.set(None);
                        }
                        tx.scroll_to("image-canvas", at[0], at[1]);
                    })
                    .child(if width * zoom <= inner_w {
                        picture.self_center()
                    } else {
                        picture.self_start()
                    }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_decode_completion_wakes_loading_and_error_previews() {
        let (send, receive) = std::sync::mpsc::channel();
        let state = State::new(Arc::new(move || {
            let _ = send.send(());
        }));
        for (bytes, fails) in [
            (include_bytes!("../assets/icon.png").as_slice(), false),
            (&[1u8][..], true),
        ] {
            assert!(!state.poll());
            let image = state
                .cache
                .load_mime(bytes.to_vec(), "image/png", 900.0, 2.0);
            receive
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            assert!(state.poll(), "decoder completion must request a new view");
            assert!(image.is_ready());
            assert_eq!(image.error().is_some(), fails);
        }
    }
}
