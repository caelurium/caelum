//! Map discussion order to patch order independently of collapsed files and diff layout.
use crate::panels::ReviewView;
use caelum_core::application::Review;
use caelum_protocol::GitHubReviewThread;
use rune_kit::diff;
use std::collections::HashMap;

pub(in crate::panels) struct ThreadLocation {
    pub(super) id: String,
    pub(super) source: usize,
    pub(super) file: usize,
    pub(in crate::panels) at: Option<diff::LineRef>,
}

fn anchor(thread: &GitHubReviewThread) -> Option<diff::LineRef> {
    let line = thread.line.filter(|_| !thread.is_outdated)?;
    let side = if thread.diff_side == "LEFT" {
        diff::Side::Old
    } else {
        diff::Side::New
    };
    Some(diff::LineRef::new(side, line.try_into().ok()?))
}

fn file_indices(files: &[diff::FileDiff], complete: bool) -> HashMap<&str, usize> {
    let mut paths = HashMap::with_capacity(files.len());
    for (i, file) in files.iter().enumerate() {
        paths.entry(file.path()).or_insert(i);
    }
    // A current path on a later page takes precedence over a rename. Never follow copies.
    if complete {
        for (i, file) in files.iter().enumerate() {
            if file.status == diff::FileStatus::Renamed
                && let Some(old) = file.old_path.as_deref()
            {
                paths.entry(old).or_insert(i);
            }
        }
    }
    paths
}

impl ReviewView {
    pub(in crate::panels) fn sync_threads(&mut self, review: &Review) {
        if !review.files_loaded() || review.threads.is_empty() {
            self.thread_order.clear();
            self.set_review_annotations(Vec::new());
            return;
        }
        let files = self.diff.files();
        // Replacing the patch resets annotations_hash. On replies and resolution
        // changes, reuse the anchors if every thread still occupies its old slot.
        if self.annotations_hash != 0
            && self.thread_order.len() == review.threads.len()
            && self.thread_order.iter().all(|loc| {
                review.threads.get(loc.source).is_some_and(|thread| {
                    thread.id == loc.id
                        && thread.path == files[loc.file].path()
                        && anchor(thread) == loc.at
                })
            })
        {
            return;
        }

        let paths = file_indices(files, review.next_page().is_none());
        let mut order = Vec::with_capacity(review.threads.len());
        let mut notes = Vec::new();
        for (source, thread) in review.threads.iter().enumerate() {
            let Some(&file) = paths.get(thread.path.as_str()) else {
                continue;
            };
            let position = anchor(thread).and_then(|at| {
                let row = crate::code_view::patch_row(&files[file], at)?;
                notes.push(diff::Annotation::new(file, at, &thread.id));
                Some((row, at))
            });
            let location = ThreadLocation {
                id: thread.id.clone(),
                source,
                file,
                at: position.map(|(_, at)| at),
            };
            // Outdated, file-level and off-patch notes follow the last inline comment.
            order.push((position.map_or(usize::MAX, |(row, _)| row), location));
        }
        order.sort_by_key(|(row, location)| (location.file, *row));
        self.thread_order = order.into_iter().map(|(_, location)| location).collect();
        self.set_review_annotations(notes);
    }

    pub(in crate::panels::review) fn file_threads<'a>(
        &'a self,
        threads: &'a [GitHubReviewThread],
        path: &str,
    ) -> impl Iterator<Item = (&'a ThreadLocation, &'a GitHubReviewThread)> {
        self.thread_order
            .chunk_by(|a, b| a.file == b.file)
            .filter(move |group| self.diff.files()[group[0].file].path() == path)
            .flatten()
            .filter_map(|loc| {
                let thread = threads.get(loc.source)?;
                (thread.id == loc.id).then_some((loc, thread))
            })
    }

    pub(in crate::panels) fn thread_location(&self, id: &str) -> Option<&ThreadLocation> {
        self.thread_order.iter().find(|loc| loc.id == id)
    }

    pub(super) fn thread_index(&self) -> Option<usize> {
        let id = self.active_thread.as_ref()?;
        self.thread_order.iter().position(|loc| &loc.id == id)
    }
}

#[cfg(test)]
mod tests {
    use crate::live::live_mut;

    #[test]
    fn removing_an_unloaded_thread_rebinds_the_remaining_comment_to_its_new_slot() {
        let mut state = crate::evaluation::design();
        crate::evaluation::scene(&mut state, "review");
        let l = live_mut(&mut state);
        let key = l.panels.review.clone().unwrap();
        let review = l.app.services.reviews.get_mut(&key).unwrap();
        review.threads[0].path = "not-loaded.rs".into();
        let id = review.threads[1].id.clone();
        let path = review.threads[1].path.clone();
        l.app.services.revision += 1;
        l.sync_panels();
        assert_eq!(l.panels.review_view.thread_order.len(), 1);

        l.app
            .services
            .reviews
            .get_mut(&key)
            .unwrap()
            .threads
            .remove(0);
        l.app.services.revision += 1;
        l.sync_panels();
        let review = &l.app.services.reviews[&key];
        let (_, thread) = l
            .panels
            .review_view
            .file_threads(&review.threads, &path)
            .next()
            .unwrap();
        assert_eq!(thread.id, id);
    }
}
