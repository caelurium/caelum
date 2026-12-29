//! A single, read-only patch. Browsing here must not replace a pending review editor.
use crate::{
    Workspace, code_view,
    live::{live, live_mut},
    overview, ui,
};
use caelum_core::application::{Review, Workspace as Application};
use caelum_protocol::GitHubPullRequestFile;
use rune::{El, ScrollSpec, Tx, col, row};
use rune_kit::{
    Kit, ScrollBar,
    diff::{DiffLabel, DiffState},
};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Default)]
pub(crate) struct ReviewPreview {
    owner: Option<(String, String)>,
    revision: u64,
    patch_hash: u64,
    diff: DiffState,
}

// Only the inputs to code_view::review_files affect the parsed patch.
fn patch_hash(file: &GitHubPullRequestFile) -> u64 {
    let mut hash = DefaultHasher::new();
    (&file.path, &file.patch, &file.previous_path, &file.status).hash(&mut hash);
    hash.finish()
}

impl ReviewPreview {
    pub(crate) fn path(&self) -> Option<&str> {
        self.diff.files().first().map(|f| f.path())
    }

    fn select(&mut self, file: &GitHubPullRequestFile) {
        self.patch_hash = patch_hash(file);
        self.diff
            .set_files(code_view::review_files(std::slice::from_ref(file)));
    }

    pub(crate) fn sync(&mut self, app: &Application, project: &str, url: &str) -> bool {
        let same = self
            .owner
            .as_ref()
            .is_some_and(|(p, u)| p == project && u == url);
        if same && self.revision == app.services.revision {
            return false;
        }
        let new_owner = (!same).then(|| (project.to_owned(), url.to_owned()));
        let Some(review) = new_owner
            .as_ref()
            .or(self.owner.as_ref())
            .and_then(|owner| app.services.reviews.get(owner))
            .filter(|r| r.files_loaded())
        else {
            return false;
        };
        let files = review.files();
        if let Some(file) = self
            .path()
            .filter(|_| same)
            .and_then(|path| files.iter().find(|f| f.path == path))
        {
            // A comment, a check or another file page also bumps the service revision.
            let hash = patch_hash(file);
            if self.patch_hash != hash {
                code_view::replace_files(
                    &mut self.diff,
                    code_view::review_files(std::slice::from_ref(file)),
                );
                self.patch_hash = hash;
            }
        } else if let Some(file) = files.first() {
            self.select(file);
        } else {
            self.diff = Default::default();
        }
        if new_owner.is_some() {
            self.owner = new_owner;
        }
        self.revision = app.services.revision;
        true
    }
}

const ROW: f32 = 34.;

fn file_row(s: &Workspace, owner: &(String, String), i: usize, k: &Kit) -> El {
    let l = live(s);
    let file = &l.app.services.reviews[owner].files()[i];
    let selected = l.overview.prs.files.path() == Some(&file.path);
    let path = file.path.clone();
    let target = owner.clone();
    let line = row()
        .w_full()
        .h(ROW - 1.)
        .center_y()
        .gap(8.)
        .px(8.)
        .child(code_view::file_label(&path, k).grow(1.))
        .children(file.patch.is_none().then(|| ui::caption("No patch", k)))
        .child(overview::changes(file.additions, file.deletions, k));
    let button = ui::inline_action(ui::selected_row(line, selected, k), k)
        .label(&path)
        .help(&path)
        .focus_selected(selected)
        .hover_fill(k.c.hover)
        .on_press(move |s: &mut Workspace, tx: &mut Tx| {
            let l = live_mut(s);
            let Some(file) = l
                .app
                .services
                .reviews
                .get(&target)
                .and_then(|r| r.files().iter().find(|f| f.path == path))
            else {
                return;
            };
            l.overview.prs.files.select(file);
            tx.scroll_to_instant("pr-diff/scroll", 0., 0.);
            tx.focus("pr-diff", false);
        });
    col().w_full().child(button).child(ui::divider(k))
}

pub(crate) fn view(
    s: &Workspace,
    project: &str,
    url: &str,
    review: &Review,
    height: f32,
    k: &Kit,
) -> El {
    if review.files().is_empty() {
        return ui::empty("No changed files", "", k);
    }
    let owner = (project.to_owned(), url.to_owned());
    let key = owner.clone();
    let kit = k.clone();
    let files = col()
        .w_full()
        .growth(rune::GrowthSpec::default())
        .virtual_rows(
            review.files().len(),
            ROW,
            move |s: &Workspace, i| {
                format!(
                    "overview-preview-file-{}",
                    live(s).app.services.reviews[&key].files()[i].path
                )
                .into()
            },
            move |s: &Workspace, i| file_row(s, &owner, i, &kit),
        );
    let lines = if height < 680. { 3 } else { 5 };
    let nav = col()
        .key("pr-files-list")
        .w_full()
        .h(review.files().len().min(lines) as f32 * ROW)
        .focus_group()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(files)
        .scroll_bar(k);
    let diff = code_view::patch(
        k,
        |s| &live(s).overview.prs.files.diff,
        |s| &mut live_mut(s).overview.prs.files.diff,
    )
    .key("pr-diff")
    .labels(|label| matches!(label, DiffLabel::BinaryFile).then(|| "Patch unavailable".into()))
    .build(s, k)
    .focusable(true)
    .on_key(|s: &mut Workspace, ev, tx| {
        code_view::key(&mut live_mut(s).overview.prs.files.diff, ev, tx)
    });
    col()
        .key("pr-files")
        .w_full()
        .min_h(0.)
        .grow(1.)
        .gap(8.)
        .pt(6.)
        .pb(12.)
        .child(nav)
        .children(super::more_files(s, k, project, url, review))
        .child(diff.grow(1.).min_h(0.))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn feedback_refresh_reuses_the_selected_patch_but_file_changes_replace_it() {
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "review");
        let l = live_mut(&mut state);
        let key = l.panels.review.as_ref().unwrap();
        let mut preview = ReviewPreview::default();
        preview.sync(&l.app, &key.0, &key.1);
        preview.select(&l.app.services.reviews[key].files()[1]);
        let patch = preview.diff.shared_files();
        l.app.services.reviews.get_mut(key).unwrap().threads.clear();
        l.app.services.revision += 1;
        preview.sync(&l.app, &key.0, &key.1);
        assert!(Rc::ptr_eq(&patch, &preview.diff.shared_files()));

        let review = l.app.services.reviews.get_mut(key).unwrap();
        let mut files = review.files().to_vec();
        files[1].patch = None;
        files.swap(0, 1);
        crate::evaluation::seed_review_files(review, files, None);
        l.app.services.revision += 1;
        preview.sync(&l.app, &key.0, &key.1);
        assert_eq!(preview.path(), Some(patch[0].path()));
        assert!(preview.diff.files()[0].binary);
    }
}
