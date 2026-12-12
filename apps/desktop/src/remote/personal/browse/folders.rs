//! Filter one completed directory listing locally. Only entering a folder starts SSH work.
use super::{Phase, SshDirectory, join, navigate, parent};
use crate::{Workspace, live::live_mut, ui};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, icon, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};
use std::rc::Rc;

const SEARCH: &str = "ssh-browse-search";
const LIST: &str = "ssh-browse-list";
const ROW: f32 = 32.;
const VISIBLE: usize = 5;

pub(super) struct Listing {
    directory: Rc<SshDirectory>,
    filter: TextEdit,
    cursor: Option<usize>,
}

fn mounted(s: &mut Workspace) -> Option<&mut Listing> {
    let browser = super::super::active_mut(live_mut(s))
        .browse
        .browser
        .as_mut()?;
    match &mut browser.phase {
        Phase::Ready(listing) => Some(listing),
        _ => None,
    }
}

fn reset(s: &mut Workspace, tx: &mut Tx) {
    if let Some(listing) = mounted(s) {
        listing.cursor = (!listing.filter.text.trim().is_empty()).then_some(0);
        tx.scroll_to_y(LIST, 0.);
    }
}

impl Listing {
    pub(super) fn new(directory: SshDirectory) -> Box<Self> {
        Box::new(Self {
            directory: Rc::new(directory),
            filter: TextEdit::default(),
            cursor: None,
        })
    }

    pub(super) fn view(&self, machine: &str, k: &Kit) -> El {
        let directory = &self.directory;
        let query = self.filter.text.trim().to_lowercase();
        let matches: Vec<_> = (0..directory.folders.len())
            .filter(|&i| {
                if query.is_empty() {
                    return true;
                }
                let name = directory.folders[i].to_lowercase();
                query.split_whitespace().all(|word| name.contains(word))
            })
            .collect();
        let results = Rc::new(Results {
            machine: machine.to_owned(),
            directory: directory.clone(),
            matches,
            cursor: self.cursor,
        });
        let mut panel = col().w_full().min_w(0.);
        let up = parent(&directory.path);
        let search = directory.folders.len() > VISIBLE;
        if search || up.is_some() {
            let mut bar = row().w_full().center_y().gap(6.);
            if search {
                let keys = results.clone();
                let input = ui::picker::input(&self.filter, "Filter folders", "Filter folders…", k)
                    .autofocus()
                    .on_input_key(move |s, ev, tx| keys.key(s, ev, tx));
                let filter = ui::picker::filter(
                    input,
                    SEARCH,
                    &self.filter,
                    |s| Some(&mut mounted(s)?.filter),
                    reset,
                    k,
                );
                bar = bar.child(filter.min_w(0.).shrink().grow(1.));
            }
            if let Some(parent) = up {
                let owner = machine.to_owned();
                let path = parent.clone();
                bar = bar.child(
                    ui::Button::new("Parent folder")
                        .icon(&glyphs::CHEVRON_UP)
                        .variant(ButtonVariant::GhostMuted)
                        .on_press(move |s| navigate(s, &owner, Some(path.clone())))
                        .build(k)
                        .key("ssh-browse-up")
                        .description(&parent)
                        .help(parent),
                );
            }
            panel = panel.child(bar).child(ui::divider(k));
        }
        let height = ROW * results.matches.len().clamp(1, VISIBLE) as f32;
        let rows = if results.matches.is_empty() {
            let label = if query.is_empty() {
                "No subfolders"
            } else {
                "No matching folders"
            };
            ui::caption(label, k)
                .padding(8.)
                .role("status")
                .key("ssh-browse-empty")
        } else {
            let keys = results.clone();
            let kit = k.clone();
            col()
                .w_full()
                .growth(rune::GrowthSpec::default())
                .role("list")
                .label("Folders")
                .virtual_rows(
                    results.matches.len(),
                    ROW,
                    move |_: &Workspace, i| keys.row_key(i).into(),
                    move |_: &Workspace, i| results.row(i, &kit),
                )
        };
        panel
            .child(
                col()
                    .key(LIST)
                    .w_full()
                    .h(height)
                    .focus_group()
                    .scroll(ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(rows)
                    .scroll_bar(k),
            )
            .children(directory.truncated.then(|| {
                ui::caption(
                    format!("Showing the first {} folders", directory.folders.len()),
                    k,
                )
                .key("ssh-browse-truncated")
            }))
    }
}

struct Results {
    machine: String,
    directory: Rc<SshDirectory>,
    matches: Vec<usize>,
    cursor: Option<usize>,
}

impl Results {
    fn name(&self, i: usize) -> &str {
        &self.directory.folders[self.matches[i]]
    }

    fn row_key(&self, i: usize) -> String {
        format!("ssh-browse-dir-{}", self.name(i))
    }

    fn key(&self, s: &mut Workspace, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let len = self.matches.len();
        let next = match ev.key {
            Key::Escape => return super::dismiss(s, tx),
            Key::Enter => {
                if let Some(i) = self.cursor.filter(|i| *i < len)
                    && !tx.key_repeat()
                {
                    navigate(
                        s,
                        &self.machine,
                        Some(join(&self.directory.path, self.name(i))),
                    );
                }
                return true;
            }
            Key::Up | Key::Down if len == 0 => return true,
            Key::Up => (self.cursor.unwrap_or(0) + len - 1) % len,
            Key::Down => self.cursor.map_or(0, |i| (i + 1) % len),
            _ => return false,
        };
        if let Some(listing) = mounted(s) {
            listing.cursor = Some(next);
            tx.scroll_center_in_instant(LIST, self.row_key(next));
        }
        true
    }

    fn row(&self, i: usize, k: &Kit) -> El {
        let name = self.name(i);
        let path = join(&self.directory.path, name);
        let owner = self.machine.clone();
        k.interactive(
            row()
                .w_full()
                .h(ROW)
                .px(8.)
                .gap(8.)
                .center_y()
                .radius(k.radius.md)
                .fill(if self.cursor == Some(i) {
                    k.c.hover
                } else {
                    rune::Color::TRANSPARENT
                })
                .child(icon(&ui::FOLDER, 14.).color(k.c.icon_muted).a11y_hidden())
                .child(
                    text(name)
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .min_w(0.)
                        .grow(1.)
                        .truncate_middle(),
                ),
        )
        .role("button")
        .label(format!("Open folder {name}"))
        .description(&path)
        .help(&path)
        .focusable(true)
        .focus_ring(1.5, -1.5, k.c.border_focus)
        .on_press(move |s| navigate(s, &owner, Some(path.clone())))
    }
}
