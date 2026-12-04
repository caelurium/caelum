//! Offline Mermaid rendering for inline transcript and Markdown diagrams.
//!
//! [`render`] is synchronous and must run on a background worker. It returns only after the
//! raster is decoded and ready, so callers can hand it straight to `Tx::copy_image` or a native
//! image view. Parsing, layout and rasterization never touch the network, a browser, a runtime
//! process or user-selected files; Mermaid directives are parsed only for layout config, and SVG
//! image references are refused before rasterization.
//!
//! Rasters start at [`RASTER_SCALE`] pixels per logical point, plus [`PADDING`] points of themed
//! margin on each side. Larger diagrams lower that scale uniformly to fit [`MAX_RASTER_SIDE`] and
//! [`MAX_RASTER_PIXELS`]. [`Rendered::scale`] records the actual pixels per logical point, so
//! dividing [`rune::Image::size`] by it recovers the size to draw at.

use std::{
    borrow::Cow,
    sync::{Arc, OnceLock},
};

use mermaid_svg::{Diagram, ast::SequenceItem};
use resvg::{tiny_skia, usvg};
use rune::{Color, Family, Image, ImageCache};

/// Raster pixels per logical point. A 2× raster stays crisp on Retina displays and when zoomed.
pub(super) const RASTER_SCALE: f32 = 2.0;

/// Logical margin around the diagram, in points.
const PADDING: f32 = 16.0;

/// Base label size in logical points.
const FONT_SIZE: f32 = 15.0;

/// Largest accepted source, before parsing. Streaming callers should pass only closed fences.
const MAX_SOURCE_BYTES: usize = 64 * 1024;
const MAX_SOURCE_LINES: usize = 2_000;
const MAX_LINE_BYTES: usize = 8 * 1024;

/// Work bounds checked before parsing: layout items, `&` fanout and block nesting.
const MAX_STATEMENTS: usize = 400;
const MAX_ITEMS: usize = 800;
const MAX_LAYOUT_ITEMS: usize = 500;
const MAX_FANOUT: usize = 24;
const MAX_BLOCKS: usize = 8;

/// Reject absurd layout geometry before scaling. This is a sanity guard, not the render bound:
/// large but reasonable diagrams lower their raster scale instead of failing.
const MAX_LOGICAL_SIDE: f32 = 16_384.0;

/// Raster bounds, checked before allocating the pixmap. Four million pixels stays below the
/// desktop cache's 64 MiB decoded budget once mip levels are included.
const MAX_RASTER_SIDE: u32 = 4_096;
const MAX_RASTER_PIXELS: u64 = 4 * 1024 * 1024;

/// Theme colours used by a diagram snapshot, packed as sRGB `0xRRGGBBAA`. Derived from the
/// active [`rune_kit::Kit`] so a light/dark switch invalidates the renderer's cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Palette {
    dark: bool,
    surface: u32,
    text: u32,
    muted: u32,
    border: u32,
    node_fill: u32,
    node_border: u32,
    line: u32,
    cluster_fill: u32,
    note_fill: u32,
    note_border: u32,
    font_family: &'static str,
}

impl Palette {
    pub(super) fn from_kit(k: &rune_kit::Kit) -> Self {
        let surface = k.c.layer_01;
        Self {
            dark: k.dark,
            surface: pack(surface),
            text: pack(k.c.text_base),
            muted: pack(k.c.text_muted),
            border: pack(k.c.border_base),
            node_fill: pack(over(k.c.layer_03, surface)),
            node_border: pack(k.c.border_strong),
            line: pack(k.alpha(k.c.text_base, 0.45)),
            cluster_fill: pack(k.alpha(k.c.text_base, if k.dark { 0.05 } else { 0.03 })),
            note_fill: pack(k.c.warning.bg),
            note_border: pack(k.c.warning.border),
            font_family: match k.ty.ui.family {
                Family::Sans => "sans-serif",
                Family::Mono | Family::SystemMono => "monospace",
                Family::Named(name) => name,
            },
        }
    }
}

/// A decoded diagram raster and the scale that maps its pixels to logical points.
#[derive(Clone)]
pub(super) struct Rendered {
    pub(super) image: Image,
    pub(super) scale: f32,
}

fn over(top: Color, bottom: Color) -> Color {
    let a = top.a;
    let mix = |top: f32, bottom: f32| top * a + bottom * (1.0 - a);
    Color {
        r: mix(top.r, bottom.r),
        g: mix(top.g, bottom.g),
        b: mix(top.b, bottom.b),
        a: 1.0,
    }
}

/// Renders `source` to a fully decoded, theme-matched raster.
///
/// Only flowcharts, sequence, state, class and entity-relationship diagrams are supported.
/// Returns `None` for other diagram types, malformed or oversized sources, and absurd layout
/// geometry. Syntax failures are intentionally silent so callers can keep showing the raw code
/// block.
pub(super) fn render(source: &str, palette: Palette) -> Option<Rendered> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    bounded(source)?;
    let (diagram, _) = mermaid_svg::parse_with_meta(source).ok()?;
    if layout_items(&diagram)? > MAX_LAYOUT_ITEMS {
        return None;
    }
    let svg = mermaid_svg::render_diagram_with(&diagram, &theme(palette)).ok()?;
    let tree = usvg::Tree::from_str(&svg, &options(palette)).ok()?;
    let raster = raster_size(logical_size(&tree))?;
    let rgba = rasterize(&tree, raster, palette)?;
    let image = image(raster.size, rgba)?;
    Some(Rendered {
        image,
        scale: raster.scale,
    })
}

fn layout_items(diagram: &Diagram) -> Option<usize> {
    Some(match diagram {
        Diagram::Flowchart(flow) => flow.nodes.len() + flow.edges.len() + flow.subgraphs.len(),
        Diagram::Sequence(sequence) => {
            sequence.participants.len() + sequence_items(&sequence.items)
        }
        Diagram::State(state) => {
            state.states.len()
                + state.transitions.len()
                + state.composites.len()
                + state.notes.len()
        }
        Diagram::Class(class) => {
            class.classes.len()
                + class.relations.len()
                + class.namespaces.len()
                + class.notes.len()
                + class
                    .classes
                    .iter()
                    .map(|class| class.members.len())
                    .sum::<usize>()
        }
        Diagram::Er(er) => {
            er.entities.len()
                + er.relations.len()
                + er.entities
                    .iter()
                    .map(|entity| entity.attributes.len())
                    .sum::<usize>()
        }
        _ => return None,
    })
}

fn sequence_items(items: &[SequenceItem]) -> usize {
    let mut total = 0usize;
    for item in items {
        total = total.saturating_add(1);
        match item {
            SequenceItem::Alt(branches)
            | SequenceItem::Par(branches)
            | SequenceItem::Critical(branches) => {
                for branch in branches {
                    total = total.saturating_add(sequence_items(&branch.items));
                }
            }
            SequenceItem::Loop(block) | SequenceItem::Opt(block) | SequenceItem::Break(block) => {
                total = total.saturating_add(sequence_items(&block.items));
            }
            SequenceItem::Rect(rect) => {
                total = total.saturating_add(sequence_items(&rect.items));
            }
            _ => {}
        }
    }
    total
}

fn font_family(p: Palette) -> String {
    match p.font_family {
        "sans-serif" => "sans-serif".to_owned(),
        "monospace" => "monospace, sans-serif".to_owned(),
        name => format!("{name}, sans-serif"),
    }
}

fn theme(p: Palette) -> mermaid_svg::Theme {
    mermaid_svg::Theme {
        fg: css(p.text),
        fg_muted: css(p.muted),
        bg: css(p.surface),
        actor_fill: css(p.node_fill),
        actor_stroke: css(p.node_border),
        actor_text_color: Some(css(p.text)),
        lifeline: css(p.line),
        arrow_stroke: css(p.line),
        signal_text_color: Some(css(p.text)),
        note_fill: css(p.note_fill),
        note_stroke: css(p.note_border),
        activation_fill: css(p.node_fill),
        activation_stroke: css(p.node_border),
        frame_label_fill: css(p.node_fill),
        title_color: Some(css(p.text)),
        flow_node_fill: css(p.node_fill),
        flow_node_stroke: css(p.node_border),
        flow_edge_stroke: css(p.line),
        flow_label_bg: css(p.surface),
        flow_cluster_fill: css(p.cluster_fill),
        flow_cluster_stroke: css(p.border),
        font_family: font_family(p).into(),
        font_size: FONT_SIZE.into(),
        responsive: false,
        ..if p.dark {
            mermaid_svg::Theme::dark()
        } else {
            mermaid_svg::Theme::default_theme()
        }
    }
}

/// Resolve the generic `sans-serif` family when the platform font database has no default alias.
/// `fontdb` defaults to Arial, which is absent from many minimal Linux installs.
const SANS_FALLBACKS: &[&str] = &[
    "Inter",
    "Helvetica Neue",
    "Helvetica",
    "Arial",
    "DejaVu Sans",
    "Liberation Sans",
    "Noto Sans",
    "Segoe UI",
    "SF Pro Text",
];

fn fonts() -> Arc<usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut fonts = usvg::fontdb::Database::new();
            fonts.load_system_fonts();
            if fonts
                .query(&usvg::fontdb::Query {
                    families: &[usvg::fontdb::Family::SansSerif],
                    ..Default::default()
                })
                .is_none()
                && let Some(family) = SANS_FALLBACKS.iter().find_map(|candidate| {
                    fonts
                        .faces()
                        .flat_map(|face| &face.families)
                        .find(|(family, _)| family.eq_ignore_ascii_case(candidate))
                        .map(|(family, _)| family.clone())
                })
            {
                fonts.set_sans_serif_family(family);
            }
            Arc::new(fonts)
        })
        .clone()
}

fn options(palette: Palette) -> usvg::Options<'static> {
    usvg::Options {
        font_family: font_family(palette),
        font_size: FONT_SIZE,
        fontdb: fonts(),
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, _, _| None),
            resolve_string: Box::new(|_, _| None),
        },
        ..usvg::Options::default()
    }
}

fn logical_size(tree: &usvg::Tree) -> [f32; 2] {
    let size = tree.size();
    [size.width(), size.height()].map(|side| (side + PADDING * 2.0).ceil())
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Raster {
    size: (u32, u32),
    scale: f32,
}

fn raster_size(logical: [f32; 2]) -> Option<Raster> {
    if !logical
        .iter()
        .all(|side| (1.0..=MAX_LOGICAL_SIDE).contains(side))
    {
        return None;
    }
    let [width, height] = logical.map(f64::from);
    let ideal = f64::from(RASTER_SCALE)
        .min(f64::from(MAX_RASTER_SIDE) / width.max(height))
        .min((MAX_RASTER_PIXELS as f64 / (width * height)).sqrt());
    // Fit the transform inside an integer pixel budget, including when f32 rounds upwards.
    let [max_w, max_h] = [width, height].map(|side| (side * ideal).floor().max(1.0));
    let target = (max_w / width).min(max_h / height);
    let mut scale = target as f32;
    if f64::from(scale) > target {
        scale = scale.next_down();
    }
    let [w, h] = [width, height].map(|side| (side * f64::from(scale)).ceil() as u32);
    (w.max(h) <= MAX_RASTER_SIDE && u64::from(w) * u64::from(h) <= MAX_RASTER_PIXELS).then_some(
        Raster {
            size: (w, h),
            scale,
        },
    )
}

fn rasterize(tree: &usvg::Tree, raster: Raster, palette: Palette) -> Option<Vec<u8>> {
    let mut pixmap = tiny_skia::Pixmap::new(raster.size.0, raster.size.1)?;
    let [r, g, b, a] = palette.surface.to_be_bytes();
    pixmap.fill(tiny_skia::Color::from_rgba8(r, g, b, a));
    let transform = tiny_skia::Transform::from_scale(raster.scale, raster.scale)
        .post_translate(PADDING * raster.scale, PADDING * raster.scale);
    resvg::render(tree, transform, &mut pixmap.as_mut());
    Some(pixmap.take())
}

fn image(raster: (u32, u32), rgba: Vec<u8>) -> Option<Image> {
    let cache = ImageCache::new(Arc::new(|| {}));
    let image = cache.rgba(raster.0, raster.1, rgba);
    image.wait().ok()?;
    Some(image)
}

fn bounded(source: &str) -> Option<GraphFamily> {
    if source.is_empty()
        || source.len() > MAX_SOURCE_BYTES
        || source.lines().count() > MAX_SOURCE_LINES
        || source.lines().any(|line| line.len() > MAX_LINE_BYTES)
        || source.bytes().filter(|&b| b == b'&').count() > MAX_FANOUT
        || source
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return None;
    }

    let mut scan = Scan::default();
    let mut directive = false;
    for raw in source.lines() {
        let line = raw.trim();
        if directive {
            if let Some((_, rest)) = line.split_once("}%%") {
                directive = false;
                let rest = rest.trim();
                if !rest.is_empty() && !scan.line(rest) {
                    return None;
                }
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("%%{") {
            if let Some((_, rest)) = rest.split_once("}%%") {
                let rest = rest.trim();
                if !rest.is_empty() && !scan.line(rest) {
                    return None;
                }
            } else {
                directive = true;
            }
            continue;
        }
        if line.starts_with("%%") {
            continue;
        }
        let line = without_comment(line).trim();
        if line.is_empty() {
            continue;
        }
        if !scan.line(line) {
            return None;
        }
    }
    if directive || scan.front_matter || scan.depth != 0 {
        return None;
    }
    scan.family
}

fn without_comment(line: &str) -> &str {
    let mut quoted = false;
    for (at, symbol) in line.match_indices(['"', '%']) {
        if symbol == "\"" {
            quoted = !quoted;
        } else if !quoted && line[at..].starts_with("%%") {
            return &line[..at];
        }
    }
    line
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GraphFamily {
    Flowchart,
    Sequence,
    State,
    Class,
    Er,
}

impl GraphFamily {
    fn of(kind: &str) -> Option<Self> {
        Some(match kind {
            "graph" | "flowchart" | "flowchart-elk" => Self::Flowchart,
            "sequenceDiagram" => Self::Sequence,
            "stateDiagram" | "stateDiagram-v2" => Self::State,
            "classDiagram" => Self::Class,
            "erDiagram" => Self::Er,
            _ => return None,
        })
    }
}

#[derive(Default)]
struct Scan {
    front_matter: bool,
    content: bool,
    family: Option<GraphFamily>,
    statements: usize,
    items: usize,
    depth: usize,
}

impl Scan {
    fn line(&mut self, line: &str) -> bool {
        let line = line.trim_end_matches(';').trim_end();
        if line.is_empty() {
            return true;
        }
        if !self.content && line == "---" {
            self.front_matter = true;
            self.content = true;
            return true;
        }
        self.content = true;
        if self.front_matter {
            if line == "---" {
                self.front_matter = false;
            }
            return true;
        }
        if self.family.is_none() {
            let kind = line
                .split_once(|c: char| c.is_whitespace() || c == ';')
                .map_or(line, |(kind, _)| kind);
            let Some(family) = GraphFamily::of(kind) else {
                return false;
            };
            self.family = Some(family);
        }
        if self.family == Some(GraphFamily::Flowchart) && line.contains(';') {
            let (mut quoted, mut label, mut brackets) = (false, false, 0usize);
            return line
                .split(|c| {
                    match c {
                        '"' if !label => quoted = !quoted,
                        '|' if !quoted => label = !label,
                        '[' | '(' | '{' if !quoted && !label => brackets += 1,
                        ']' | ')' | '}' if !quoted && !label => {
                            brackets = brackets.saturating_sub(1)
                        }
                        ';' if brackets == 0 && !quoted && !label => return true,
                        _ => {}
                    }
                    false
                })
                .all(|part| self.count(part.trim()));
        }
        self.count(line)
    }

    fn count(&mut self, line: &str) -> bool {
        self.statements += 1;
        let links = line.matches("--").count() + line.matches("..").count();
        self.items = self.items.saturating_add(1 + links * 2);
        if self.statements > MAX_STATEMENTS || self.items > MAX_ITEMS {
            return false;
        }
        if line == "end" || line == "}" {
            let Some(next) = self.depth.checked_sub(1) else {
                return false;
            };
            self.depth = next;
        } else if self.family.is_some_and(|family| opens_block(family, line)) {
            self.depth += 1;
            if self.depth > MAX_BLOCKS {
                return false;
            }
        }
        true
    }
}

fn opens_block(family: GraphFamily, line: &str) -> bool {
    match family {
        GraphFamily::Flowchart => starts_word(line, "subgraph"),
        GraphFamily::Sequence => [
            "loop", "alt", "opt", "par", "par_over", "critical", "break", "rect", "box",
        ]
        .iter()
        .any(|frame| starts_word(line, frame)),
        GraphFamily::Class | GraphFamily::Er | GraphFamily::State => line.ends_with('{'),
    }
}

fn starts_word(line: &str, word: &str) -> bool {
    line.strip_prefix(word).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .chars()
                .next()
                .is_some_and(|c| c.is_whitespace() || c == '[')
    })
}

fn pack(color: Color) -> u32 {
    u32::from_be_bytes(rgba8(color))
}

fn rgba8(color: Color) -> [u8; 4] {
    let channel =
        |value: f32| (rune::color::srgb_encode(value.clamp(0.0, 1.0)) * 255.0).round() as u8;
    [
        channel(color.r),
        channel(color.g),
        channel(color.b),
        (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    ]
}

fn css(color: u32) -> Cow<'static, str> {
    format!("#{color:08x}").into()
}

#[cfg(test)]
mod tests;
