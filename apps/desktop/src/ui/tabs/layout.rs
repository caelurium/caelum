//! Measure the open tabs against the space between the sidebar and titlebar actions.
use super::{Label, State};
use rune_kit::shell::{TabDragMode, TabDragPhase, TabDragState, TabOverflow};

pub(super) const GAP: f32 = 3.;
pub(super) const LIST: &str = "thread-tabs-bar-list";
pub(super) const SCROLL: &str = "thread-tabs-bar-scroll";
const NEW_TAB: f32 = 20.;
const SWITCHER: f32 = 24.;
const MIN_WIDTH: f32 = 100.;
const SCOPED_MIN_WIDTH: f32 = 124.;
const TITLE_START: f32 = 10.;
const TITLE_END: f32 = 26.;
const PROJECT_MAX: f32 = 140.;
const CRUMB_GAP: f32 = 7.;
// Rune leaves room for the badge, then a shared close/status slot and
// a fade on active, hovered and marked tabs.
const WITH_SLOT: f32 = 38. + 20.;
const FADE: f32 = 16.;

// Keep the title slot (none on Home) and its space while pointing. Selection,
// activity and accessibility still follow the live tab. A projectless thread
// can gain an Attach action and change the space available in the titlebar.
#[derive(Clone, Copy)]
pub(super) struct PointerLayout {
    pub title: Option<usize>,
    pub viewport: Option<f32>,
}

impl State {
    // Rune replaces the drag distance with a uniform slot on release.
    // Resolve the last move against the same widths as the preview, even
    // when that move and the release arrive before the next paint.
    pub(super) fn track_drag(&mut self, widths: &[f32]) -> &mut TabDragState {
        self.drop_slot = placement(&self.drag, widths).map(|p| p.to);
        &mut self.drag
    }
}

// Rune reveals partially visible tabs on press. Keep the tab under the
// pointer for that commit; leaving the strip reveals the new selection.
pub(super) fn keep_scroll(left: Option<f32>, tx: &mut rune::Tx) {
    if let Some(left) = left {
        tx.read_layout(LIST, move |_: &mut crate::Workspace, rect, tx| {
            if let Some([x, ..]) = rect {
                tx.scroll_to_instant(SCROLL, left - x, 0.);
            }
        });
    }
}

pub(super) fn font(k: &rune_kit::Kit) -> rune::TextStyle {
    rune::TextStyle {
        weight: k.ty.ui_medium.weight,
        tracking: 0.,
        ..k.ty.ui_compact
    }
}

pub(super) fn title(label: &Label, k: &rune_kit::Kit, width: f32) -> rune::El {
    let mut line = rune::row()
        .pin(Some(TITLE_START), Some(0.), Some(TITLE_END), Some(0.))
        .center_y()
        .a11y_hidden();
    if let Some(project) = label.breadcrumb {
        line = line
            .gap(CRUMB_GAP)
            .child(
                rune::text(project)
                    .key("thread-project")
                    .font(k.ty.ui_compact)
                    .color(k.c.text_muted)
                    .max_w(PROJECT_MAX.min(width * 0.32))
                    .truncate(),
            )
            .child(rune::text("/").font(k.ty.ui_compact).color(k.c.text_faint));
    }
    line.child(
        rune::text(label.title)
            .key("group-title")
            .font(font(k))
            .color(if label.active {
                k.c.text_base
            } else {
                k.c.text_muted
            })
            .group_color(k.c.text_base)
            .truncate()
            .min_w(0.)
            .shrink(),
    )
}

pub(super) fn breadcrumb_width(project: &str, k: &rune_kit::Kit) -> f32 {
    let measure = |s| rune::text::measure(s, &[], k.ty.ui_compact, None).0.ceil();
    measure(project).min(PROJECT_MAX) + measure("/") + 2. * CRUMB_GAP
}

// The slot is shared by close and activity. Reserve it even at rest so
// hovering or starting work never changes which words are visible.
pub(super) fn shorten<'a>(
    label: &Label<'a>,
    width: f32,
    k: &rune_kit::Kit,
) -> std::borrow::Cow<'a, str> {
    let room = width - WITH_SLOT;
    let title = label.text;
    if label.text_width <= room {
        return title.into();
    }
    let font = font(k);
    let mut last = None;
    for (i, _) in title.match_indices(char::is_whitespace) {
        let prefix = title[..i].trim_end();
        if rune::text::measure(prefix, &[], font, None).0 + font.size > room {
            break;
        }
        last = Some(prefix);
    }
    last.map_or_else(|| title.into(), |prefix| format!("{prefix}…").into())
}

pub(super) struct Layout {
    pub widths: Vec<f32>,
    pub crowded: bool,
    pub trailing: f32,
    pub overflow: TabOverflow,
    pub drag: Option<Placement>,
}

pub(super) fn measure(
    tabs: &State,
    labels: &[Label],
    selected: Option<usize>,
    viewport: Option<f32>,
) -> Layout {
    let count = labels.len();
    let viewport = viewport.unwrap_or(f32::INFINITY);
    let room = viewport - count as f32 * GAP;
    let mut widths = Vec::with_capacity(count);
    // Keep widths by position, not identity, until Rune releases its close lock.
    let locked = tabs.drag.width_lock.is_some() && count <= tabs.locked_widths.len();
    let hidden = tabs.visible.len() > count;
    if locked {
        widths.extend_from_slice(&tabs.locked_widths[..count]);
    } else if !hidden {
        fit(&mut widths, labels, selected, viewport - NEW_TAB);
    }
    // Check fit before adding the switcher. Count the close/status slot even
    // on idle tabs so a background update cannot move the strip.
    let crowded = hidden
        || (count > 1
            && (widths.iter().sum::<f32>() + NEW_TAB > room + 0.5
                || labels.iter().enumerate().any(|(i, label)| {
                    if label.slot.scoped {
                        return label.text_width + chrome(label) > widths[i];
                    }
                    let fade = if selected == Some(i) { FADE } else { 0. };
                    label.text_width + chrome(label) + fade > widths[i]
                })));
    let trailing = if crowded {
        NEW_TAB + GAP + SWITCHER
    } else {
        NEW_TAB
    };
    if crowded && !locked {
        widths.clear();
        fit(&mut widths, labels, selected, viewport - trailing);
    }
    let overflow = TabOverflow::ShrinkThenScroll {
        min_width: MIN_WIDTH,
        max_width: widths.iter().sum::<f32>() / count.max(1) as f32,
        pinned_width: 36.,
        fade_width: 12.,
    };
    Layout {
        drag: placement(&tabs.drag, &widths),
        widths,
        crowded,
        trailing,
        overflow,
    }
}

fn chrome(label: &Label) -> f32 {
    if label.slot.scoped {
        TITLE_START + TITLE_END
    } else {
        WITH_SLOT
    }
}

fn fit(widths: &mut Vec<f32>, labels: &[Label], selected: Option<usize>, viewport: f32) {
    let mut room = viewport - labels.len() as f32 * GAP;
    if let [label] = labels
        && label.breadcrumb.is_some()
    {
        // Keep + beside the title, even when a lone thread has a very short name.
        widths.push(
            (TITLE_START + label.text_width + TITLE_END)
                .clamp(100., 520.)
                .min(room.max(0.)),
        );
        return;
    }
    widths.extend(labels.iter().map(|l| l.text_width + chrome(l) + FADE));
    if widths.iter().sum::<f32>() > room {
        // Lend half the fade after short project names to longer titles.
        for (width, label) in widths.iter_mut().zip(labels) {
            if label.text != label.title {
                *width -= FADE / 2.;
            }
        }
    }
    if let Some(first) = labels.iter().position(|l| l.slot.scoped) {
        let end = labels
            .iter()
            .rposition(|l| l.slot.scoped)
            .map_or(first + 1, |last| last + 1);
        let longest = widths[first..end].iter().copied().fold(140., f32::max);
        widths[first..end].fill(longest.min(200.));
    }
    if let Some(i) = selected {
        if labels[i].slot.scoped {
            // Prioritize the active tab without crushing sibling titles.
            let cap = (viewport * 0.42).clamp(160., 280.);
            let title = labels[i].text_width + chrome(&labels[i]);
            widths[i] = title.max(widths[i]).min(cap);
        } else {
            let available = room - (labels.len() - 1) as f32 * MIN_WIDTH;
            widths[i] = widths[i].clamp(168., 520.).min(available.max(132.));
        }
        room -= widths[i];
    }
    // Fit short labels first and share the remaining space among longer ones.
    let mut inline = [0; 32];
    let mut overflow;
    let n = labels.len() - usize::from(selected.is_some());
    let rest = if n <= inline.len() {
        &mut inline[..n]
    } else {
        overflow = vec![0; n];
        &mut overflow[..]
    };
    for (slot, index) in rest
        .iter_mut()
        .zip((0..labels.len()).filter(|i| Some(*i) != selected))
    {
        *slot = index;
    }
    rest.sort_unstable_by(|&a, &b| widths[a].total_cmp(&widths[b]));
    for (n, &i) in rest.iter().enumerate() {
        let share = room / (rest.len() - n) as f32;
        let min = if labels[i].slot.scoped {
            SCOPED_MIN_WIDTH
        } else {
            MIN_WIDTH
        };
        widths[i] = widths[i].min(share).clamp(min, 210.);
        room -= widths[i];
    }
}

#[derive(Clone, Copy)]
pub(super) struct Placement {
    from: usize,
    to: usize,
    delta: f32,
    space: f32,
}

impl Placement {
    pub fn shift(self, i: usize) -> f32 {
        if i == self.from {
            self.delta
        } else if self.from < i && i <= self.to {
            -self.space
        } else if self.to <= i && i < self.from {
            self.space
        } else {
            0.
        }
    }
}

// Rune owns the gesture and edge scrolling. Its pitch is uniform, so locate
// the dragged centre in our measured slots before sliding neighbours aside.
fn placement(drag: &TabDragState, slots: &[f32]) -> Option<Placement> {
    let TabDragPhase::Dragging(TabDragMode::Reorder {
        from,
        to,
        delta,
        pitch,
        ..
    }) = drag.phase()
    else {
        return None;
    };
    let width = *slots.get(from)?;
    let span = |slice: &[f32]| slice.iter().sum::<f32>() + slice.len() as f32 * GAP;
    let left = span(&slots[..from]);
    let right = span(&slots[from + 1..]);
    // Rune clamps travel at either end of its lane.
    let at_end =
        (to == 0 || to + 1 == slots.len()) && delta.abs() >= from.abs_diff(to) as f32 * pitch;
    let target = if from == to || at_end {
        to
    } else {
        let mut x = left + width / 2. + delta;
        slots
            .iter()
            .position(|w| {
                x -= w + GAP;
                x < 0.
            })
            .unwrap_or(slots.len() - 1)
    };
    Some(Placement {
        from,
        to: target,
        delta: delta.clamp(-left, right),
        space: width + GAP,
    })
}
