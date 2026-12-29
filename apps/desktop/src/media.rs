use crate::{
    Workspace, copy_feedback,
    live::{live, live_mut},
    panels::Content,
    quiet_button,
    ui::{self, Button},
};
use caelum_core::application::{Attachment, Task, presentation::Media};
use rune::{Cursor, El, Image, ImageCache, SurfaceFit, Waker, col, row};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::{Rc, Weak},
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

const MAX_DECODED_ENTRIES: usize = 32;
const MAX_DECODED_BYTES: usize = 64 * 1024 * 1024;
// Allow a larger working set for visible images. After a view change, keep
// only a small warm cache for scrolling back to recently seen content.
pub(crate) const WARM_BYTES: usize = 12 * 1024 * 1024;
const MAX_HASH_CACHE: usize = 64;
pub(crate) const THUMBNAIL_WIDTH: f32 = 420.;

type Decoded = HashMap<blake3::Hash, Cached>;

#[derive(Default)]
struct Cached {
    used: u64,
    // Each load owns its own slot. A late worker can't overwrite a newer
    // request for the same image after eviction.
    result: Arc<OnceLock<Result<Image, String>>>,
    // Only mounted thumbnail callbacks keep the encoded snapshot alive.
    snapshot: Weak<String>,
}

impl Cached {
    fn bytes(&self) -> usize {
        match self.result.get() {
            Some(Ok(image)) => image.decoded_bytes(),
            _ => 0,
        }
    }

    fn snapshot(&mut self, data: &str) -> Rc<String> {
        self.snapshot.upgrade().unwrap_or_else(|| {
            let source = Rc::new(data.to_owned());
            self.snapshot = Rc::downgrade(&source);
            source
        })
    }
}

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

fn trim_decoded(decoded: &mut Decoded, budget: usize, keep_recent: Option<u64>) {
    // Mips can materialize after decode, so measure the live buffers on each trim.
    let mut bytes: usize = decoded.values().map(Cached::bytes).sum();
    // On insertion make room for one new entry. Between views only reclaim
    // old pixel buffers, leaving pending requests and recent images alone.
    let fits = |bytes, len| match keep_recent {
        Some(_) => bytes <= budget,
        None => bytes < budget && len < MAX_DECODED_ENTRIES,
    };
    if fits(bytes, decoded.len()) {
        return;
    }
    let mut oldest: Vec<_> = decoded
        .iter()
        .filter(|(_, entry)| keep_recent.is_none_or(|now| now.saturating_sub(entry.used) > 1))
        .map(|(&id, entry)| (entry.used, id))
        .collect();
    oldest.sort_unstable_by_key(|&(used, _)| used);
    for (_, id) in oldest {
        if fits(bytes, decoded.len()) {
            break;
        }
        let cost = decoded[&id].bytes();
        if keep_recent.is_some() && cost == 0 {
            continue;
        }
        decoded.remove(&id);
        bytes = bytes.saturating_sub(cost);
    }
}

pub struct State {
    cache: Arc<ImageCache>,
    thumbnails: RefCell<HashMap<(&'static str, bool), Image>>,
    decoded: RefCell<Decoded>,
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
        let flag = changed.clone();
        let wake: Waker = Arc::new(move || {
            flag.store(true, Ordering::Release);
            wake();
        });
        Self {
            cache: Arc::new(ImageCache::new(wake.clone())),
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
    pub(crate) fn trim(&self, commit: u64) {
        trim_decoded(&mut self.decoded.borrow_mut(), WARM_BYTES, Some(commit));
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
    fn hash_data(&self, data: &str, thumbnail: bool) -> blake3::Hash {
        let bytes = data.as_bytes();
        let key = (
            bytes.as_ptr() as usize,
            bytes.len(),
            sample_signature(bytes),
        );
        // A reused allocation can match all three samples. Only reuse a
        // thumbnail key if the mounted callback still owns the exact bytes.
        if let Some(&id) = self.hashes.borrow().get(&key)
            && let Some(entry) = self.decoded.borrow().get(&id)
            && entry
                .snapshot
                .upgrade()
                .map_or(!thumbnail, |s| s.as_str() == data)
        {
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
        self.load_data(self.hash_data(data, false), data, fixture)
    }

    fn thumbnail(&self, data: &str, fixture: bool) -> Result<Option<(Image, Rc<String>)>, String> {
        let id = self.hash_data(data, true);
        let Some(image) = self.load_data(id, data, fixture)? else {
            return Ok(None);
        };
        let mut decoded = self.decoded.borrow_mut();
        Ok(decoded
            .get_mut(&id)
            .map(|entry| (image, entry.snapshot(data))))
    }

    fn load_data(
        &self,
        id: blake3::Hash,
        data: &str,
        fixture: bool,
    ) -> Result<Option<Image>, String> {
        self.cached(id, data, fixture, move |cache, data| {
            let (mime, bytes) = Attachment::image_bytes(data).ok_or("Unsupported image")?;
            // Reuse the data URL digest instead of hashing the entire raster again.
            // SVGs still need Rune's size-aware MIME handling.
            Ok(match mime.as_str() {
                "image/png" | "image/jpeg" | "image/webp" | "image/gif" | "image/bmp" => {
                    cache.load_keyed(*id.as_bytes(), bytes)
                }
                _ => cache.load_mime(bytes, &mime, 900., 2.),
            })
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
        let mut decoded = self.decoded.borrow_mut();
        if let Some(entry) = decoded.get_mut(&id) {
            entry.used = generation;
            return entry.result.get().cloned().transpose();
        }
        trim_decoded(&mut decoded, MAX_DECODED_BYTES, None);
        let entry = Cached {
            used: generation,
            ..Default::default()
        };
        let slot = entry.result.clone();
        decoded.insert(id, entry);
        drop(decoded);
        if fixture {
            let result = slot.get_or_init(|| decode(&self.cache, data));
            (self.wake)();
            return result.clone().map(Some);
        }
        let cache = self.cache.clone();
        let target = Arc::downgrade(&slot);
        let wake = self.wake.clone();
        let data = data.to_owned();
        std::thread::spawn(move || {
            let result = decode(&cache, &data);
            if let Some(slot) = target.upgrade() {
                let _ = slot.set(result);
                wake();
            }
        });
        Ok(None)
    }
}

// Rune decodes the pixels after the data URL or remote bytes have been loaded.
// Only deterministic fixtures wait for that second stage.
fn ready(image: Option<Image>, fixture: bool) -> Result<Option<Image>, String> {
    let Some(image) = image else {
        return Ok(None);
    };
    if fixture {
        image.wait().map_err(|error| error.to_string())?;
    } else if !image.is_ready() {
        return Ok(None);
    } else if let Some(error) = image.error() {
        return Err(error.to_string());
    }
    Ok(Some(image))
}

pub(crate) fn review_image(
    s: &Workspace,
    project: &str,
    source: &str,
    request: caelum_core::github::ReviewImage,
) -> Option<Image> {
    let l = live(s);
    let image = if l.fixture {
        l.media.image(data(s, project, source)?, true)
    } else {
        l.media.cached(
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
    };
    ready(image.ok()?, l.fixture).ok().flatten()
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
    let app = &mut live_mut(s).app;
    let session = &app.sessions[index];
    let sources: Vec<_> = positions
        .iter()
        .filter_map(|&i| session.conversation.entries.get(i))
        .flat_map(|e| &e.media)
        .filter(|m| !m.source.starts_with("data:"))
        .map(|m| (session.scope.project.clone(), m.source.clone()))
        .filter(|key| !app.services.images.contains_key(key))
        .collect();
    let mut changed = false;
    for (project, source) in sources {
        let task = Task::Image { project, source };
        if !app.services.busy(&task) && app.services.error(&task).is_none() {
            app.task(task);
            changed = true;
        }
    }
    changed
}

pub fn thumbnail(s: &Workspace, k: &Kit, project: &str, media: &Media, trigger: String) -> El {
    let l = live(s);
    let Some(data) = data(s, project, &media.source) else {
        let task = Task::Image {
            project: project.into(),
            source: media.source.clone(),
        };
        return Button::new(if l.app.services.error(&task).is_some() {
            "Retry image"
        } else {
            "Loading image…"
        })
        .disabled(l.app.services.busy(&task))
        .on_press(move |s: &mut Workspace| live_mut(s).app.task(task.clone()))
        .build(k)
        .key(trigger);
    };
    let (image, source) = match l.media.thumbnail(data, l.fixture) {
        Ok(Some(thumbnail)) => thumbnail,
        Ok(None) => return ui::skeleton("Loading image", 2, k).key(trigger),
        Err(error) => return ui::notice("Image unavailable", &error, k).key(trigger),
    };
    if l.fixture {
        let _ = image.wait();
    }
    if let Some(error) = image.error() {
        return ui::caption(error.to_string(), k).key(trigger);
    }
    let owner = project.to_owned();
    let name = media.name.clone();
    // Give captionless prompts an intrinsic width. Let the actual available
    // width determine height so the rounded clip and pixel surface agree.
    let ratio = image.size().map_or(1., |[w, h]| w as f32 / h as f32);
    rune::el()
        .w((170. * ratio).min(THUMBNAIL_WIDTH))
        .max_w_full()
        .aspect_ratio(ratio)
        .radius(8.0)
        .fill(ui::tonal_fill(k))
        .clip_rounded(8.0)
        .focus_ring(1.5, 0.0, k.c.border_focus)
        .child(
            rune::el()
                .w_full()
                .h_full()
                .pixels_fit(image.pixels(), SurfaceFit::Fit)
                .label(&name)
                .role("img"),
        )
        .label(format!("Inspect {name}"))
        .key(trigger.clone())
        .role("button")
        .focusable(true)
        .on_press(move |s: &mut Workspace| {
            let l = live_mut(s);
            crate::panels::visit(l, crate::panels::Placement::Detail, |p| {
                p.open_image(
                    owner.clone(),
                    Media {
                        name: name.clone(),
                        source: source.as_ref().clone(),
                    },
                )
            });
            l.panels.return_focus_to(trigger.clone());
        })
}

pub fn attachment_thumbnail(s: &Workspace, k: &Kit, attachment: &Attachment) -> El {
    let l = live(s);
    let image = l.media.image(&attachment.content, l.fixture);
    match image.and_then(|image| ready(image, l.fixture)) {
        Ok(Some(image)) => rune::el()
            .radius(3.0)
            .pixels_fit(image.pixels(), SurfaceFit::Fit)
            .label(&attachment.path)
            .role("img"),
        Ok(None) => ui::caption("…", k).label("Loading image preview"),
        Err(error) => ui::caption("!", k)
            .color(k.c.danger.fg)
            .label("Image preview unavailable")
            .help(error),
    }
    .size(22.0, 22.0)
}

pub(crate) fn view(
    s: &Workspace,
    k: &Kit,
    project: &str,
    name: &str,
    source: &str,
    viewport: &Viewport,
) -> Content {
    let Some(data) = data(s, project, source) else {
        return ui::caption("Image unavailable", k).into();
    };
    match Picture::load(s, name, Source::Data(data), viewport) {
        Ok(Some(picture)) => picture.view(s, k, false),
        Ok(None) => ui::skeleton("Loading image", 3, k).into(),
        Err(error) => ui::notice("Image unavailable", &error, k).into(),
    }
}

pub(crate) enum Source<'a> {
    Data(&'a str),
    Svg(&'a str),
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
    pub(crate) fn load(
        s: &Workspace,
        name: &str,
        source: Source<'_>,
        viewport: &Viewport,
    ) -> Result<Option<Self>, String> {
        let l = live(s);
        let image = match source {
            Source::Data(data) => l.media.image(data, l.fixture)?,
            Source::Svg(svg) => l.media.cached(
                blake3::derive_key("caelum file svg", svg.as_bytes()).into(),
                svg,
                l.fixture,
                |cache, svg| Ok(cache.svg(svg.as_bytes(), 900., 2.)),
            )?,
        };
        Ok(
            ready(image, l.fixture)?
                .map(|image| Self::new(name, image, viewport.clone(), 1., None)),
        )
    }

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

    pub(crate) fn view(&self, s: &Workspace, k: &Kit, expanded: bool) -> Content {
        let body = if self.viewport.0.source_visible.get()
            && let Some(source) = &self.source
        {
            col()
                .w_full()
                .padding(14.)
                .scroll_xy()
                .child(
                    rune::text(source.as_ref())
                        .font(k.ty.mono)
                        .color(k.c.text_base)
                        .selectable(true),
                )
                .scroll_bar(k)
        } else {
            self.canvas(k)
        };
        Content {
            body,
            heading: None,
            media_actions: Some(self.actions(s, k, expanded)),
        }
    }

    fn actions(&self, s: &Workspace, k: &Kit, expanded: bool) -> El {
        let mut tools = row().center_y().gap(4.);
        let route = live(s).panels.route_id().unwrap_or_default();
        let copy_key = format!("copy-image-{route}");
        let icon = if let Some(source) = &self.source {
            let toggle = self.viewport.clone();
            let show = !toggle.0.source_visible.get();
            let key = format!("copy-source-{route}");
            let copy = source.clone();
            tools = tools
                .child(
                    Button::new(if show { "Source" } else { "Rendered" })
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |_: &mut Workspace| toggle.0.source_visible.set(show))
                        .build(k)
                        .px(6.)
                        .h(24.)
                        .key("media-source-toggle"),
                )
                .child(
                    copy_feedback::button(s, &key, "Copy diagram source")
                        .on_press(move |s: &mut Workspace, tx: &mut rune::Tx| {
                            copy_feedback::text(s, tx, key.clone(), copy.to_string())
                        })
                        .build(k),
                );
            &glyphs::FILE_IMAGE
        } else {
            &glyphs::COPY
        };
        let image = self.image.clone();
        tools = tools.child(
            copy_feedback::button_with_icon(s, &copy_key, "Copy image", icon)
                .on_press(move |_: &mut Workspace, tx: &mut rune::Tx| {
                    copy_feedback::image(tx, copy_key.clone(), &image)
                })
                .build(k)
                .key("media-copy"),
        );
        if !expanded {
            let picture = self.clone();
            tools = tools.child(
                quiet_button(&ui::EXPAND, "Expand")
                    .on_press(move |s: &mut Workspace| picture.expand(s, "media-expand".into()))
                    .build(k)
                    .key("media-expand"),
            );
        }
        tools
    }

    fn zoom_bar(&self, k: &Kit, fit: f32, zoom: f32, [w, h]: [u32; 2]) -> El {
        static MINUS: rune::Icon = rune::Icon {
            name: "zoom-out",
            view: 16.,
            body: r#"<path d="M3 8h10" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#,
        };
        let step = |icon, label: &str, value| {
            let viewport = self.viewport.clone();
            quiet_button(icon, label)
                .disabled(zoom == value)
                .on_press(move |_: &mut Workspace| viewport.0.zoom.set(Some(value)))
                .build(k)
                .size(28., 28.)
                .radius(14.)
        };
        let preset = |title, label: &str, value| {
            let viewport = self.viewport.clone();
            let active = viewport.0.zoom.get() == value;
            Button::new(title)
                .variant(if active {
                    ButtonVariant::Neutral
                } else {
                    ButtonVariant::GhostMuted
                })
                .on_press(move |_: &mut Workspace| viewport.0.zoom.set(value))
                .build(k)
                .self_center()
                .h(28.)
                .px(10.)
                .radius(14.)
                .label(label)
                .help(label)
                .checked(active)
        };
        let bar = row()
            .key("media-zoom")
            .role("group")
            .label("Zoom")
            .self_center()
            .center_y()
            .gap(2.)
            .padding(4.)
            .radius(18.)
            .fill(if k.dark { k.c.layer_03 } else { k.c.bg_base })
            .child(step(&MINUS, "Zoom out", (zoom / 1.4).max(fit.min(0.1))))
            .child(
                rune::text(format!("{:.0}%", zoom * 100.))
                    .font(k.ty.small.mono())
                    .color(k.c.text_base)
                    .w(40.)
                    .align(rune::Align::Center)
                    .help(format!("{w} × {h} pixels"))
                    .role("status"),
            )
            .child(step(&crate::PLUS, "Zoom in", (zoom * 1.4).min(8.)))
            .child(ui::divider(k).size(1., 14.).mx(4.))
            .child(preset("Fit", "Fit", None).key("media-fit"))
            .child(preset("1:1", "Actual size", Some(1.)).key("media-actual"));
        k.elevate(bar, &k.elevation.raised)
    }

    fn canvas(&self, k: &Kit) -> El {
        let Self {
            name,
            image,
            viewport,
            scale,
            ..
        } = self;
        let [px_w, px_h] = image.size().unwrap_or([640, 400]);
        let (width, height) = (px_w as f32 / scale, px_h as f32 / scale);
        let [_, _, inner_w, inner_h] =
            rune::memo::window_layout("image-canvas").unwrap_or([0., 0., 640., 340.]);
        let (inner_w, inner_h) = (inner_w.max(1.), inner_h.max(1.));
        let fit = (inner_w / width).min(inner_h / height).min(1.0);
        let zoom = viewport.0.zoom.get().unwrap_or(fit);
        let scroll = viewport.clone();
        let drag_viewport = viewport.clone();
        let keyboard = viewport.clone();
        let (w, h) = (width * zoom, height * zoom);
        let cursor = if w <= inner_w + 0.5 && h <= inner_h + 0.5 {
            Cursor::Default
        } else if viewport.0.drag_start.get().is_some() {
            Cursor::Grabbing
        } else {
            Cursor::Grab
        };
        // Only soften a reduced preview. At 1:1 every corner pixel is inspectable.
        let radius = if viewport.0.zoom.get().is_none() && fit < 1. {
            k.radius.lg.min(w.min(h) * 0.05)
        } else {
            0.
        };
        let picture = rune::el()
            .key("media-image")
            .size(w, h)
            .radius(radius)
            .pixels(image.pixels())
            .label(name)
            .role("img");
        col()
            .w_full()
            .padding(12.)
            .pb(14.)
            .gap(12.)
            .child(
                col()
                    .key("image-canvas")
                    .label(format!("{name} canvas"))
                    .description("Drag or use the arrow keys to pan")
                    .cursor(cursor)
                    .focusable(true)
                    .no_focus_ring()
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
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
                    // Centre each fitting axis without putting overflow before the scroll origin.
                    .child(
                        col()
                            .size(w.max(inner_w), h.max(inner_h))
                            .center()
                            .child(picture),
                    ),
            )
            .child(self.zoom_bar(k, fit, zoom, [px_w, px_h]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trim_counts_materialized_mips_and_keeps_recent_and_pending_images() {
        let cache = ImageCache::new(Arc::new(|| {}));
        let mut decoded = Decoded::new();
        for i in 1..=3 {
            let image = cache.rgba(4, 4, vec![i; 64]);
            image.wait().unwrap();
            image.with_mip(1, |_, _, _| ()).unwrap();
            decoded.insert(
                blake3::hash(&[i]),
                Cached {
                    used: u64::from(i),
                    result: Arc::new(OnceLock::from(Ok(image))),
                    ..Default::default()
                },
            );
        }
        decoded.insert(blake3::hash(&[0]), Cached::default());
        trim_decoded(&mut decoded, 3 * 64, Some(3));
        assert!(!decoded.contains_key(&blake3::hash(&[1])));
        trim_decoded(&mut decoded, 0, Some(3));
        assert_eq!(decoded.len(), 3);
        trim_decoded(&mut decoded, 64, None);
        assert!(decoded.is_empty());
    }

    #[test]
    fn pending_loads_share_one_result_and_wake_on_failure() {
        let (release, wait) = std::sync::mpsc::channel();
        let (wake, ready) = std::sync::mpsc::channel();
        let state = State::new(Arc::new(move || {
            let _ = wake.send(());
        }));
        let id = blake3::hash(b"one");
        let first = state.cached(id, "one", false, move |_, _| {
            wait.recv().unwrap();
            Err("Failed to fetch".into())
        });
        assert!(matches!(first, Ok(None)));
        let again = || state.cached(id, "one", true, |_, _| panic!("duplicate decode"));
        assert!(matches!(again(), Ok(None)));
        release.send(()).unwrap();
        ready
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        assert!(state.poll());
        assert!(matches!(again(), Err(error) if error == "Failed to fetch"));
    }

    #[test]
    fn mounted_thumbnails_share_a_snapshot_without_pinning_it_in_the_cache() {
        let state = State::default();
        let image =
            Attachment::image("icon.png".into(), include_bytes!("../assets/icon.png")).unwrap();
        let mut data = image.content;
        let (first, snapshot) = state.thumbnail(&data, true).unwrap().unwrap();
        first.wait().unwrap();
        let (second, other) = state.thumbnail(&data, true).unwrap().unwrap();
        assert_eq!(first.id(), second.id());
        assert!(Rc::ptr_eq(&snapshot, &other));
        drop(other);
        let weak = Rc::downgrade(&snapshot);
        drop(snapshot);
        assert!(weak.upgrade().is_none());
        // Same allocation, size and sampled bytes, but no longer valid base64.
        data.replace_range(100..101, "!");
        assert!(state.thumbnail(&data, true).is_err());
    }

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
