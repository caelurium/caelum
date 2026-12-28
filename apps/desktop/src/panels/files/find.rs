//! Find in the current preview. The counter and navigation share one set of
//! matching lines, including when a refresh replaces the file under the cursor.
use super::{Live, Workspace, context_project, live_mut};
use crate::context::EditMenu;
use crate::panels::{Find, Target};
use crate::{quiet_button, ui};
use rune::{El, Tx, row};
use rune_kit::{Kit, diff, glyphs};

#[derive(Default)]
pub(super) struct Matches {
    revision: u64,
    owner: Target,
    query: String,
    lines: Vec<u32>,
}

impl Matches {
    fn lines(&mut self, revision: u64, owner: &Target, content: &str, query: &str) -> &[u32] {
        if self.revision != revision || self.owner != *owner || self.query != query {
            self.revision = revision;
            self.owner.clone_from(owner);
            query.clone_into(&mut self.query);
            self.lines.clear();
            if !query.is_empty() {
                let query = query.to_lowercase();
                self.lines.extend(
                    content
                        .to_lowercase()
                        .lines()
                        .enumerate()
                        .filter(|(_, line)| line.contains(&query))
                        .map(|(i, _)| (i + 1) as u32),
                );
            }
        }
        &self.lines
    }
}

pub(in crate::panels) fn find_next(s: &mut Workspace, backwards: bool, tx: &mut Tx) {
    let l = live_mut(s);
    let Some(project) = context_project(l) else {
        return;
    };
    let Some(checkout) = l.app.services.checkouts.get(&project) else {
        return;
    };
    let Some(path) = &checkout.selected_file else {
        return;
    };
    let Some(file) = checkout.files.get(path) else {
        return;
    };
    let panels = &mut l.panels;
    let Find::Open { cursor } = &mut panels.finding else {
        return;
    };
    let owner = (project, path.clone());
    let lines = panels.browser.matches.get_mut().lines(
        l.app.services.revision,
        &owner,
        &file.content,
        &panels.find.text,
    );
    if lines.is_empty() {
        return;
    }
    let next = match *cursor {
        None => 0,
        Some(previous) if backwards => (previous + lines.len() - 1) % lines.len(),
        Some(previous) => (previous + 1) % lines.len(),
    };
    *cursor = Some(next);
    if let Some(document) = panels.documents.get_mut(&owner) {
        let line = diff::LineRef::new(diff::Side::New, lines[next]);
        document
            .diff
            .set_selection(Some(diff::LineRange::line(0, line)));
        document.diff.scroll_to_line(0, line, tx);
    }
}

pub(super) fn bar(l: &Live, owner: &Target, content: &str, k: &Kit) -> Option<El> {
    let Find::Open { cursor } = l.panels.finding else {
        return None;
    };
    let find = &l.panels.find;
    let status = (!find.text.is_empty()).then(|| {
        let total = l
            .panels
            .browser
            .matches
            .borrow_mut()
            .lines(l.app.services.revision, owner, content, &find.text)
            .len();
        if total == 0 {
            "No matches".to_owned()
        } else if let Some(at) = cursor.filter(|&i| i < total) {
            format!("{}/{total}", at + 1)
        } else {
            total.to_string()
        }
    });
    let field = ui::field(find, "Find in file", "Find in file…", k)
        .label("Find in file")
        .placeholder("Find in file…", k.c.text_muted)
        .color(k.c.text_base)
        .single_line()
        .grow(1.0)
        .min_w(0.0)
        .edit_menu_changed(
            "local-file-search",
            |s| Some(&mut live_mut(s).panels.find),
            |s, tx| {
                if let Find::Open { cursor } = &mut live_mut(s).panels.finding {
                    *cursor = None;
                }
                find_next(s, false, tx);
            },
        )
        .on_submit(|s: &mut Workspace, tx| find_next(s, false, tx));
    Some(
        row()
            .w_full()
            .center_y()
            .gap(4.0)
            .child(field)
            .children(status.map(|status| ui::caption(status, k).px(4.0)))
            .child(
                quiet_button(&glyphs::CHEVRON_UP, "Previous match")
                    .on_press(|s: &mut Workspace, tx: &mut Tx| find_next(s, true, tx))
                    .build(k),
            )
            .child(
                quiet_button(&glyphs::CHEVRON_DOWN, "Next match")
                    .on_press(|s: &mut Workspace, tx: &mut Tx| find_next(s, false, tx))
                    .build(k),
            )
            .child(
                quiet_button(&glyphs::CLOSE, "Close find")
                    .on_press(|s: &mut Workspace| {
                        let l = live_mut(s);
                        l.panels.close_find();
                        l.focus();
                    })
                    .build(k)
                    .key("close-local-file-search"),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_counts_lines_and_follows_query_tab_and_file_changes() {
        let mut matches = Matches::default();
        let mut owner = ("project".into(), "first".into());
        let text = "Café CAFÉ\r\nother\r\ncafé";
        assert_eq!(matches.lines(1, &owner, text, "cAfÉ"), [1, 3]);
        assert_eq!(matches.lines(1, &owner, text, "other"), [2]);
        owner.1 = "second".into();
        assert_eq!(matches.lines(1, &owner, "other", "other"), [1]);
        assert!(matches.lines(2, &owner, "updated", "other").is_empty());
        assert!(matches.lines(2, &owner, "updated", "").is_empty());
    }
}
