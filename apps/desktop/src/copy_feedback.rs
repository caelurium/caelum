//! Brief, local acknowledgement for copy controls.

use std::time::Duration;

use rune::{El, Tx};
use rune_kit::{IconButton, IconButtonVariant, Kit, glyphs};

use crate::Workspace;

const HOLD_SECONDS: f64 = 1.5;

/// The one control that most recently copied, and when its acknowledgement ends.
#[derive(Default)]
pub(crate) struct Feedback {
    active: Option<(String, f64)>,
    failed: bool,
}

impl Feedback {
    pub(crate) fn is_active(&self, key: &str, now: f64) -> bool {
        self.active
            .as_ref()
            .is_some_and(|(active, until)| active == key && now < *until)
    }

    pub(crate) fn code_status(&self, now: f64) -> Option<(&str, bool)> {
        let (key, until) = self.active.as_ref()?;
        (now < *until && key.starts_with("copy-code-")).then_some((key, self.failed))
    }

    fn mark(&mut self, key: String, tx: &mut Tx, failed: bool) {
        self.active = Some((key, tx.clock() + HOLD_SECONDS));
        self.failed = failed;
        tx.wake_after(Duration::from_secs_f64(HOLD_SECONDS));
    }

    /// Clear a finished acknowledgement, reporting whether the view must draw again.
    pub(crate) fn expire(&mut self, now: f64) -> bool {
        if self.active.as_ref().is_some_and(|(_, until)| now >= *until) {
            self.active = None;
            true
        } else {
            false
        }
    }
}

/// A copy control that briefly becomes a check mark after a successful copy.
pub(crate) fn response(s: &Workspace, k: &Kit, key: String, body: String) -> El {
    let feedback_key = key.clone();
    button(s, &key, "Copy response")
        .on_press(move |s: &mut Workspace, tx: &mut Tx| {
            text(s, tx, feedback_key.clone(), body.clone());
        })
        .build(k)
        .key(key)
}

pub(crate) fn button(s: &Workspace, key: &str, label: &str) -> IconButton {
    button_with_icon(s, key, label, &glyphs::COPY)
}

pub(crate) fn button_with_icon(
    s: &Workspace,
    key: &str,
    label: &str,
    icon: &'static rune::Icon,
) -> IconButton {
    if s.copy_feedback.is_active(key, s.clock) {
        crate::quiet_button(&glyphs::CHECK, "Copied").variant(IconButtonVariant::Ghost)
    } else {
        crate::quiet_button(icon, label)
    }
}

/// Copy text and acknowledge the control identified by `key`.
pub(crate) fn text(
    s: &mut Workspace,
    tx: &mut Tx,
    key: impl Into<String>,
    value: impl Into<String>,
) {
    tx.copy(value);
    s.copy_feedback.mark(key.into(), tx, false);
}

pub(crate) fn image(tx: &mut Tx, key: String, image: &rune::Image) {
    tx.copy_image_then(image, move |s: &mut Workspace, result, tx| {
        if result.is_ok() {
            s.copy_feedback.mark(key, tx, false);
        }
    });
}

/// Snapshot for Markdown's deferred frame builders. Code and diff indices
/// are separate counters, so both the message owner and frame kind matter.
#[derive(Clone)]
pub(crate) struct CodeCopy {
    owner: u64,
    status: Option<(String, bool)>,
}

impl CodeCopy {
    pub(crate) fn new(s: &Workspace, owner: u64) -> Self {
        let status = s
            .copy_feedback
            .code_status(s.clock)
            .map(|(key, failed)| (key.to_owned(), failed));
        Self { owner, status }
    }

    pub(crate) fn button(
        &self,
        k: &Kit,
        kind: &str,
        index: usize,
        source: &str,
        label: &str,
    ) -> El {
        let key = format!("copy-code-{:x}-{kind}-{index}", self.owner);
        let button = match self.status.as_ref().filter(|(active, _)| active == &key) {
            Some((_, true)) => crate::quiet_button(&glyphs::WARNING, "Copy failed")
                .help("Could not copy to the clipboard. Click to retry."),
            Some((_, false)) => crate::quiet_button(&glyphs::CHECK, "Copied"),
            None => crate::quiet_button(&glyphs::COPY, label).help(label),
        };
        let code = source.to_owned();
        let feedback = key.clone();
        button
            .on_press(move |_: &mut Workspace, tx: &mut Tx| {
                let key = feedback.clone();
                tx.copy_then(code.clone(), move |s: &mut Workspace, result, tx| {
                    if !matches!(result, Err(rune::CopyError::Superseded)) {
                        s.copy_feedback.mark(key, tx, result.is_err());
                    }
                });
            })
            .build(k)
            .key(key)
            .size(24., 24.)
    }

    pub(crate) fn image_button(
        &self,
        k: &Kit,
        index: usize,
        picture: rune::Image,
        label: &str,
    ) -> El {
        let key = format!("copy-code-{:x}-image-{index}", self.owner);
        let button = match self.status.as_ref().filter(|(active, _)| active == &key) {
            Some((_, true)) => crate::quiet_button(&glyphs::WARNING, "Copy failed")
                .help("Could not copy image to the clipboard. Click to retry."),
            Some((_, false)) => crate::quiet_button(&glyphs::CHECK, "Copied"),
            None => crate::quiet_button(&glyphs::FILE_IMAGE, label).help("Copy image to clipboard"),
        };
        let feedback = key.clone();
        button
            .on_press(move |_: &mut Workspace, tx: &mut Tx| {
                image(tx, feedback.clone(), &picture);
            })
            .build(k)
            .key(key)
            .size(24., 24.)
    }
}
