use crate::Workspace;
use crate::context::EditMenu;
use crate::live::{Live, live, live_mut};
use crate::panels::{Panels, ReviewView, Target};
use caelum_core::application::{Review, Task, Workspace as Application};
use caelum_protocol::{GitHubDiffSide, GitHubReviewWrite};
use rune::{El, TextEdit, Tx, text_input};
use rune_kit::{Kit, diff};

pub(super) const LINE_EDITOR: &str = "caelum:pending-line-editor";

#[derive(Clone, PartialEq, Eq)]
pub(in crate::panels) struct Owner {
    pub(super) key: Target,
    head: String,
    revision: u64,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Field {
    Summary,
    Line {
        path: String,
        side: GitHubDiffSide,
        line: u32,
    },
    Reply(String),
}

pub(in crate::panels) struct Editor {
    pub(in crate::panels) owner: Owner,
    pub(super) field: Field,
    pub(super) text: TextEdit,
    pub(super) pending_expanded: bool,
}

impl Owner {
    pub(in crate::panels) fn current(l: &Live) -> Option<Self> {
        let key = l.panels.review.as_ref()?;
        let r = l.app.services.reviews.get(key)?;
        Some(Self {
            key: key.clone(),
            head: r.writable_head()?.into(),
            revision: r.draft_revision(),
        })
    }

    pub(in crate::panels) fn matches(&self, panels: &Panels, app: &Application) -> bool {
        panels.review.as_ref() == Some(&self.key)
            && app.services.reviews.get(&self.key).is_some_and(|r| {
                r.writable_head() == Some(&self.head) && r.draft_revision() == self.revision
            })
    }

    pub(in crate::panels) fn busy(&self, l: &Live) -> bool {
        l.app.services.review_mutating(&self.key.0, &self.key.1)
    }

    pub(super) fn editable<'a>(&self, l: &'a mut Live) -> Option<&'a mut Review> {
        if l.review_visible()
            && self.matches(&l.panels, &l.app)
            && !l.base_obscured()
            && !self.busy(l)
        {
            l.app.services.reviews.get_mut(&self.key)
        } else {
            None
        }
    }

    pub(super) fn open(&self, s: &mut Workspace, field: Field) -> bool {
        let l = live_mut(s);
        let Some(r) = self.editable(l) else {
            return false;
        };
        let initial = match &field {
            Field::Summary => &r.draft.body,
            Field::Reply(id) => r.reply_drafts.get(id).map_or("", String::as_str),
            Field::Line { .. } => "",
        };
        let mut text = TextEdit::new(initial);
        text.focused = true;
        l.panels.review_view.set_review_editor(Some(Editor {
            owner: self.clone(),
            field,
            text,
            pending_expanded: false,
        }));
        true
    }

    pub(super) fn send(&self, s: &mut Workspace, action: GitHubReviewWrite, tx: &mut Tx) {
        let l = live_mut(s);
        if let Some(base) = self
            .editable(l)
            .and_then(|r| r.expected_base())
            .map(str::to_owned)
        {
            l.app.task(Task::WriteReview {
                project: self.key.0.clone(),
                url: self.key.1.clone(),
                head: self.head.clone(),
                base,
                action,
            });
            if self.busy(l) {
                l.panels.review_view.set_review_editor(None);
                tx.focus(format!("review-tab-{}", l.panels.review_view.tab), false);
            }
        }
    }
}

pub(crate) fn close(s: &mut Workspace, tx: &mut Tx) -> bool {
    let l = live_mut(s);
    let Some(editor) = l.panels.review_view.editor.as_ref() else {
        return false;
    };
    let key = match &editor.field {
        Field::Summary => super::composer::TRIGGER.into(),
        // The diff keeps the selected line and its scroll; return keyboard navigation there.
        Field::Line { .. } if l.panels.review_view.tab == 1 => "diff".into(),
        Field::Line { .. } => super::composer::TRIGGER.into(),
        Field::Reply(id) => format!("thread-reply-{id}"),
    };
    l.panels.review_view.set_review_editor(None);
    tx.focus(key, false);
    true
}

impl ReviewView {
    pub(in crate::panels) fn set_review_editor(&mut self, editor: Option<Editor>) {
        let line = |e: &Editor| matches!(e.field, Field::Line { .. });
        let update = self.editor.as_ref().is_some_and(line) || editor.as_ref().is_some_and(line);
        self.editor = editor;
        if update {
            let notes = self
                .diff
                .annotations()
                .iter()
                .filter(|a| a.id != LINE_EDITOR)
                .cloned()
                .collect();
            self.set_review_annotations(notes);
        }
    }

    pub(in crate::panels) fn set_review_annotations(&mut self, mut notes: Vec<diff::Annotation>) {
        if let Some(Field::Line { path, side, line }) = self.editor.as_ref().map(|e| &e.field)
            && let Some(file) = self
                .diff
                .files()
                .iter()
                .position(|file| file.path() == path)
        {
            let side = match side {
                GitHubDiffSide::Left => diff::Side::Old,
                GitHubDiffSide::Right => diff::Side::New,
            };
            notes.insert(
                0,
                diff::Annotation::new(file, diff::LineRef::new(side, *line), LINE_EDITOR),
            );
        }
        self.diff.set_annotations(notes);
    }
}

impl Editor {
    pub(in crate::panels) fn is_empty(&self) -> bool {
        self.text.text.is_empty()
    }

    pub(super) fn active_for<'a>(
        s: &'a Workspace,
        owner: &Owner,
        field: &Field,
    ) -> Option<&'a Self> {
        Self::active(s).filter(|e| &e.owner == owner && &e.field == field)
    }

    pub(super) fn active(s: &Workspace) -> Option<&Self> {
        let l = live(s);
        l.panels
            .review_view
            .editor
            .as_ref()
            .filter(|e| l.review_visible() && e.owner.matches(&l.panels, &l.app))
    }

    pub(super) fn input(&self, key: &str, label: &str, k: &Kit) -> El {
        let owner = self.owner.clone();
        let field = self.field.clone();
        let binding = (owner.clone(), field.clone());
        let changed = binding.clone();
        text_input(&self.text, k.ty.ui)
            .label(label)
            .placeholder(label, k.c.text_muted)
            .color(k.c.text_base)
            .selection_color(k.selection())
            .w_full()
            .min_w(0.0)
            .h(68.0)
            .padding(8.0)
            .radius(6.0)
            .fill(k.c.bg_base)
            .border(
                1.0,
                if self.text.focused {
                    k.c.border_focus
                } else {
                    k.c.border_base
                },
            )
            .edit_menu_changed(
                key,
                move |s| {
                    let l = live_mut(s);
                    let editor = l.panels.review_view.editor.as_mut()?;
                    (editor.owner == owner && editor.field == field).then_some(&mut editor.text)
                },
                move |s, _| {
                    let l = live_mut(s);
                    let Some(editor) = &l.panels.review_view.editor else {
                        return;
                    };
                    if (&editor.owner, &editor.field) != (&changed.0, &changed.1)
                        || !l.review_visible()
                        || !editor.owner.matches(&l.panels, &l.app)
                        || l.base_obscured()
                        || editor.owner.busy(l)
                    {
                        return;
                    }
                    let r = l.app.services.reviews.get_mut(&editor.owner.key).unwrap();
                    match &editor.field {
                        Field::Summary => r.draft.body.clone_from(&editor.text.text),
                        Field::Reply(id) if editor.text.text.is_empty() => {
                            r.reply_drafts.remove(id);
                        }
                        Field::Reply(id) => {
                            r.reply_drafts.insert(id.clone(), editor.text.text.clone());
                        }
                        Field::Line { .. } => {}
                    }
                },
            )
            .on_edit(move |s: &mut Workspace| {
                let panels = &mut live_mut(s).panels;
                panels
                    .review_view
                    .editor
                    .as_mut()
                    .filter(|e| (&e.owner, &e.field) == (&binding.0, &binding.1))
                    .map_or(&mut panels.detached_review_input, |e| &mut e.text)
            })
            .on_input_key(|s: &mut Workspace, ev, tx| {
                ev.key == rune::Key::Escape && crate::on_key(s, ev, tx)
            })
    }
}
