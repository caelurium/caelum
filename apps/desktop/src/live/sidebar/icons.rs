//! Local checkout pictures. Only the discovery worker touches the filesystem.
use caelum_core::{application::Workspace, projects::Project};
use regex::Regex;
use rune::{Image, ImageCache, ImageLimits, Waker, image};
use std::{
    collections::HashMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, mpsc},
};

pub(super) const SIZE: f32 = 20.;
const MAX_ICON: u64 = 2 * 1024 * 1024;
const MAX_HTML: u64 = 16 * 1024;
const CANDIDATES: &[&str] = &[
    "app/icon.svg",
    "app/icon.png",
    "src/app/icon.svg",
    "src/app/icon.png",
    "public/icon.svg",
    "public/icon.png",
    "public/favicon.svg",
    "public/favicon.png",
    "public/apple-touch-icon.png",
    "public/favicon.ico",
    "public/logo.svg",
    "public/logo.png",
    "static/favicon.svg",
    "static/favicon.png",
    "favicon.svg",
    "favicon.png",
    "favicon.ico",
    "apps/desktop/assets/icon.png",
    "assets/icon.svg",
    "assets/icon.png",
    "assets/logo.svg",
    "assets/logo.png",
    "src-tauri/icons/icon.png",
    "src-tauri/icons/128x128.png",
    "build/icon.png",
    "resources/icon.png",
    "icon.svg",
    "icon.png",
    "logo.svg",
    "logo.png",
];

#[derive(Default)]
pub(super) struct Cache {
    // None covers both pending requests and misses. Neither needs a retry on redraw.
    entries: HashMap<String, Option<Image>>,
    worker: Option<Worker>,
}

struct Worker {
    request: mpsc::Sender<String>,
    ready: mpsc::Receiver<(String, Image)>,
}

impl Cache {
    pub(super) fn start(&mut self, wake: Waker) {
        let (request, requests) = mpsc::channel::<String>();
        let (send, ready) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("project-icons".into())
            .spawn(move || {
                let mut roots = HashMap::new();
                for root in requests {
                    if let Some(image) = lookup(&mut roots, &root) {
                        if send.send((root, image)).is_err() {
                            break;
                        }
                        wake();
                    }
                }
            });
        if worker.is_ok() {
            self.worker = Some(Worker { request, ready });
        }
    }

    pub(super) fn sync(&mut self, app: &Workspace) -> bool {
        let Some(worker) = &self.worker else {
            return false;
        };
        for project in &app.projects {
            if let Some(root) = local_root(app, &project.path)
                && !self.entries.contains_key(root)
            {
                self.entries.insert(root.into(), None);
                let _ = worker.request.send(root.into());
            }
        }
        let mut changed = false;
        for (root, image) in worker.ready.try_iter() {
            self.entries.insert(root, Some(image));
            changed = true;
        }
        changed
    }

    pub(super) fn get(&self, app: &Workspace, path: &str) -> Option<&Image> {
        self.entries.get(local_root(app, path)?)?.as_ref()
    }

    pub(super) fn seed(&mut self, root: &str, image: Image) {
        self.entries.insert(root.into(), Some(image));
    }
}

fn local_root<'a>(app: &'a Workspace, path: &'a str) -> Option<&'a str> {
    // A native checkout can map back to a local source. Never probe on behalf
    // of a VM or SSH address, even when its source happens to be open.
    let local = |p: &str| Path::new(p).is_absolute() && !p.starts_with("//");
    if !local(path) {
        return None;
    }
    let root = app.group_path(path);
    local(root).then_some(root)
}

fn lookup(roots: &mut HashMap<PathBuf, Option<Image>>, path: &str) -> Option<Image> {
    let project = Project::open(path).ok()?;
    roots
        .entry(project.path().to_owned())
        .or_insert_with(|| discover(&project))
        .clone()
}

fn discover(project: &Project) -> Option<Image> {
    let load = |path: &str| {
        let file = regular_file(project, path)?;
        if file.metadata().ok()?.len() > MAX_ICON {
            return None;
        }
        let mut bytes = Vec::new();
        file.take(MAX_ICON + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > MAX_ICON {
            return None;
        }
        decode(&bytes)
    };
    if let Some(image) = CANDIDATES.iter().copied().find_map(load) {
        return Some(image);
    }
    let mut head = Vec::new();
    regular_file(project, "index.html")?
        .take(MAX_HTML)
        .read_to_end(&mut head)
        .ok()?;
    icon_links(&String::from_utf8_lossy(&head)).find_map(load)
}

fn regular_file(project: &Project, name: &str) -> Option<File> {
    let path = project.resolve_scoped_path(name).ok()?;
    if !path.is_file() {
        return None;
    }
    File::open(path).ok()
}

pub(crate) fn decode(bytes: &[u8]) -> Option<Image> {
    const PX: u32 = (SIZE * 2.) as u32;
    let limits = ImageLimits::new()
        .with_max_side(4096)
        .with_max_pixels(4 * 1024 * 1024)
        .with_max_alloc(32 * 1024 * 1024);
    let cache = ImageCache::new(Arc::new(|| {}));
    let (w, h, mut rgba) = match image::probe_raster(bytes, limits).map(|info| info.encoded_size) {
        // Measure app icon padding at source resolution, before filtering the edges.
        Ok([w, h]) if w == h => (w, h, image::raster_rgba_cover(bytes, w, limits).ok()?),
        _ => {
            // Keep wide logos fitted and give padded SVGs room to be trimmed.
            let source =
                cache.load_scaled_with_limits(bytes, PX as f32, 2., limits.with_mips(false));
            source.wait().ok()?;
            source.mip_to_rgba(0)?
        }
    };
    let (w, h, rgba) = if w == h {
        let side = trim_square(w as usize, &mut rgba)?;
        image::downsample_rgba(side, side, rgba, PX, PX)
    } else {
        let (tw, th) = image::scaled_dimensions(w, h, PX);
        image::downsample_rgba(w, h, rgba, tw, th)
    }
    .ok()?;
    if rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return None;
    }
    let icon = cache.rgba(w, h, rgba);
    icon.wait().ok()?;
    Some(icon)
}

// Only remove padding shared by all four edges, preserving the artwork's centre.
fn trim_square(side: usize, rgba: &mut Vec<u8>) -> Option<u32> {
    let (pixels, _) = rgba.as_chunks_mut::<4>();
    let visible = |p: &[u8; 4]| p[3] != 0;
    let inset = pixels
        .chunks_exact(side)
        .enumerate()
        .filter_map(|(y, row)| {
            let left = row.iter().position(visible)?;
            let right = row.iter().rev().position(visible)?;
            Some(left.min(right).min(y).min(side - 1 - y))
        })
        .min()?;
    let size = side - 2 * inset;
    if inset > 0 {
        for y in 0..size {
            let start = (y + inset) * side + inset;
            pixels.copy_within(start..start + size, y * size);
        }
        rgba.truncate(size * size * 4);
    }
    Some(size as u32)
}

fn icon_links(html: &str) -> impl Iterator<Item = &str> {
    // Skip commented-out links and script literals, including a block cut off
    // by the end of the HTML budget. Quoted attribute values can contain '>'.
    static LINKS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r#"(?isx)
                <!-- .*? (?: --> | \z )
              | <script\b .*? (?: </script\s*> | \z )
              | <link (\s (?: [^"'<>] | "[^"]*" | '[^']*' )*) >
            "#,
        )
        .unwrap()
    });
    static ATTR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"\s+([^\s"'=<>/]+)\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))"#).unwrap()
    });
    LINKS.captures_iter(html).filter_map(|tag| {
        let mut rel = None;
        let mut href = None;
        for attr in ATTR.captures_iter(tag.get(1)?.as_str()) {
            let value = (2..=4).find_map(|i| attr.get(i))?.as_str().trim();
            if attr[1].eq_ignore_ascii_case("rel") {
                rel = Some(value);
            } else if attr[1].eq_ignore_ascii_case("href") {
                href = Some(value);
            }
        }
        let mut words = rel?.split_ascii_whitespace();
        let mut kind = words.next()?;
        if kind.eq_ignore_ascii_case("shortcut") {
            kind = words.next()?;
        }
        if !kind.eq_ignore_ascii_case("icon") || words.next().is_some() {
            return None;
        }
        // A single leading slash is relative to the site root, never the OS.
        let path = href?.split(['?', '#']).next()?;
        let path = path.strip_prefix('/').unwrap_or(path);
        if path.is_empty()
            || path.starts_with('/')
            || path.contains([':', '\\', '%', '\0'])
            || path.split('/').any(|component| component == "..")
        {
            return None;
        }
        Some(path)
    })
}

#[cfg(test)]
mod tests;
