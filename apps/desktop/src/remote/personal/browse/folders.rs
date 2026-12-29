//! Filter one completed directory listing locally. Only entering a folder starts SSH work.
use super::super::{active_mut, detail::folder_row};
use super::{Phase, SshDirectory, join, navigate, parent};
use crate::{Workspace, live::live_mut, ui};
use rune::{El, Key, KeyEvent, ScrollSpec, TextEdit, Tx, col, row, text};
use rune_kit::{ButtonVariant, Kit, ScrollBar, glyphs};
use std::rc::Rc;

const SEARCH: &str = "ssh-browse-search";
const LIST: &str = "ssh-browse-list";
const ROW: f32 = 32.;
const VISIBLE: usize = 5;

pub(super) struct Listing {
    filter: TextEdit,
    results: Results,
}

fn mounted(s: &mut Workspace) -> Option<&mut Listing> {
    let browser = active_mut(live_mut(s)).browser.as_mut()?;
    match &mut browser.phase {
        Phase::Ready(listing) => Some(listing),
        _ => None,
    }
}

fn reset(s: &mut Workspace, tx: &mut Tx) {
    if let Some(listing) = mounted(s) {
        listing.results.filter(&listing.filter.text);
        tx.scroll_to_y(LIST, 0.);
    }
}

impl Listing {
    pub(super) fn new(machine: &str, directory: SshDirectory) -> Box<Self> {
        Box::new(Self {
            filter: TextEdit::default(),
            results: Results {
                machine: machine.into(),
                matches: (0..directory.folders.len()).collect(),
                directory: Rc::new(directory),
                cursor: None,
            },
        })
    }

    pub(super) fn view(&self, k: &Kit) -> El {
        let results = &self.results;
        let directory = &results.directory;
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
                let owner = results.machine.clone();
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
            let label = if directory.folders.is_empty() {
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
            let rows = results.clone();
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
                    move |_: &Workspace, i| rows.row(i, &kit),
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

/// Virtual rows and keyboard handlers share the same immutable matches between edits.
#[derive(Clone)]
struct Results {
    machine: Rc<str>,
    directory: Rc<SshDirectory>,
    matches: Rc<[usize]>,
    cursor: Option<usize>,
}

impl Results {
    fn filter(&mut self, query: &str) {
        let query = query.trim().to_lowercase();
        let folders = &self.directory.folders;
        self.cursor = (!query.is_empty()).then_some(0);
        self.matches = if query.is_empty() {
            (0..folders.len()).collect()
        } else {
            let terms: Vec<_> = query.split_whitespace().collect();
            folders
                .iter()
                .enumerate()
                .filter_map(|(i, name)| {
                    let name = name.to_lowercase();
                    terms.iter().all(|&term| name.contains(term)).then_some(i)
                })
                .collect()
        };
    }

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
            listing.results.cursor = Some(next);
            tx.scroll_center_in_instant(LIST, self.row_key(next));
        }
        true
    }

    fn row(&self, i: usize, k: &Kit) -> El {
        let name = self.name(i);
        let path = join(&self.directory.path, name);
        let owner = self.machine.clone();
        folder_row(text(name).font(k.ty.ui), self.cursor == Some(i), k)
            .h(ROW)
            .gap(8.)
            .label(format!("Open folder {name}"))
            .description(&path)
            .help(&path)
            .on_press(move |s: &mut Workspace| navigate(s, &owner, Some(path.clone())))
    }
}
