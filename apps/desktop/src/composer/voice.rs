//! Audio belongs to the visible composer only. Only the editable text enters core.
mod audio;
#[cfg(test)]
mod tests;

use super::chrome::{Draft, edit};
use crate::{
    Workspace,
    live::{Live, live_mut},
    quiet_button, ui,
};
use rune::{El, Icon, Tx, row};
use rune_kit::{ButtonVariant, Kit};
use std::os::unix::fs::PermissionsExt;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

static MIC: Icon = Icon {
    name: "microphone",
    view: 16.,
    body: r#"<g fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"><rect x="5.5" y="1.5" width="5" height="8" rx="2.5"/><path d="M3 7a5 5 0 0 0 10 0M8 12v2.5"/></g>"#,
};

pub(super) struct Note {
    owner: Draft,
    clip: Result<Clip, &'static str>,
}

struct Clip {
    phase: Phase,
    player: Option<audio::Process>,
    error: Option<&'static str>,
    dir: tempfile::TempDir,
    hex: PathBuf,
    seconds: u64,
}

enum Phase {
    Permission,
    Recording(audio::Capture, Instant),
    Stopping(audio::Capture, Instant),
    Transcribing(audio::Process, Instant),
    Review(Option<(usize, String)>),
}

impl Clip {
    fn new() -> Result<Self, &'static str> {
        let mut clip = Self::prepare(audio::hex()?)?;
        if audio::permission(true)? {
            clip.start()?;
        }
        Ok(clip)
    }

    fn prepare(hex: PathBuf) -> Result<Self, &'static str> {
        let dir = tempfile::Builder::new()
            .prefix("caelum-voice-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir()
            .map_err(|_| "Cannot create a temporary recording.")?;
        Ok(Self {
            phase: Phase::Permission,
            player: None,
            error: None,
            dir,
            hex,
            seconds: 0,
        })
    }

    fn start(&mut self) -> Result<(), &'static str> {
        let capture = audio::Capture::start(&self.dir.path().join("note.wav"))?;
        self.phase = Phase::Recording(capture, Instant::now());
        Ok(())
    }

    fn stop(&mut self) {
        if let Phase::Recording(mut capture, start) =
            std::mem::replace(&mut self.phase, Phase::Permission)
        {
            self.seconds = start.elapsed().as_secs();
            capture.stop();
            self.phase = Phase::Stopping(capture, Instant::now());
        }
    }

    fn transcribe(&mut self) {
        self.error = None;
        self.phase = match audio::transcribe(&self.hex, self.dir.path()) {
            Ok(process) => Phase::Transcribing(process, Instant::now()),
            Err(message) => {
                self.error = Some(message);
                Phase::Review(None)
            }
        };
    }

    fn tick(&mut self, l: &mut Live, owner: &Draft) -> Result<bool, &'static str> {
        let mut changed = false;
        if let Some(player) = &mut self.player {
            match player.finished() {
                Ok(false) => {}
                result => {
                    self.player = None;
                    if result.is_err() {
                        self.error = Some("Could not play this recording.");
                    }
                    changed = true;
                }
            }
        }
        match &mut self.phase {
            Phase::Permission => {
                if !audio::permission(false)? {
                    return Ok(false);
                }
                self.start()?;
            }
            Phase::Recording(capture, start) => {
                let elapsed = start.elapsed().as_secs();
                changed |= self.seconds != elapsed;
                self.seconds = elapsed;
                if capture.recording()? {
                    return Ok(changed);
                }
                self.transcribe();
            }
            Phase::Stopping(capture, start) => {
                if start.elapsed().as_secs() > 5 {
                    return Err("Could not finish the recording.");
                }
                if capture.recording()? {
                    return Ok(false);
                }
                self.transcribe();
            }
            Phase::Transcribing(process, start) => match process.finished() {
                Ok(false) if start.elapsed().as_secs() < 120 => return Ok(changed),
                Ok(true) => {
                    let text = std::fs::read_to_string(self.dir.path().join("transcript"))
                        .unwrap_or_default();
                    self.insert(l, owner, text.trim());
                }
                _ => {
                    self.error = Some("Open Hex, finish speech model setup, then retry.");
                    self.phase = Phase::Review(None);
                }
            },
            Phase::Review(_) => return Ok(changed),
        }
        Ok(true)
    }

    fn insert(&mut self, l: &mut Live, owner: &Draft, text: &str) {
        self.phase = Phase::Review(None);
        if text.is_empty() {
            self.error = Some("No speech detected.");
            return;
        }
        edit(l, owner, |editor| {
            let start = editor.text.len();
            let separator = if start == 0 || editor.text.ends_with(char::is_whitespace) {
                ""
            } else {
                " "
            };
            let added = format!("{separator}{text}");
            editor.set_caret(start);
            editor.insert(&added);
            self.phase = Phase::Review(Some((start, added)));
        });
    }
}

pub(crate) fn scene(s: &mut Workspace) {
    crate::evaluation::scene(s, "composer-empty");
    preview(live_mut(s));
}

fn preview(l: &mut Live) {
    let owner = Draft::current(l).unwrap();
    let mut clip = Clip::prepare(PathBuf::new()).unwrap();
    clip.seconds = 8;
    clip.insert(l, &owner, "Check the compact layout in both themes.");
    l.composer.voice = Some(Note {
        owner,
        clip: Ok(clip),
    });
}

fn current(l: &Live) -> Option<&Note> {
    l.composer
        .voice
        .as_ref()
        .filter(|n| Some(&n.owner) == Draft::current(l).as_ref())
}

pub(crate) fn busy(l: &Live) -> bool {
    current(l).is_some_and(|n| {
        n.clip
            .as_ref()
            .is_ok_and(|c| !matches!(c.phase, Phase::Review(_)))
    })
}

pub(crate) fn sent(l: &mut Live, owner: Draft) {
    if l.composer.voice.as_ref().is_some_and(|n| n.owner == owner) {
        l.composer.voice = None;
    }
}

pub(super) fn sync(l: &mut Live, tx: &mut Tx) -> bool {
    let Some(mut note) = l.composer.voice.take() else {
        return false;
    };
    if Some(&note.owner) != Draft::current(l).as_ref() {
        return true;
    }
    let mut changed = false;
    if let Ok(clip) = &mut note.clip {
        let interrupted = l.base_obscured()
            || matches!(note.owner, Draft::Session(i) if l.commands.side_editors.contains_key(&i) || crate::questions::active(l, i).is_some());
        if interrupted {
            if matches!(clip.phase, Phase::Recording(..)) {
                clip.stop();
                changed = true;
            }
            if matches!(clip.phase, Phase::Permission) {
                tx.wake_after(Duration::from_millis(150));
                l.composer.voice = Some(note);
                return false;
            }
        }
        match clip.tick(l, &note.owner) {
            Ok(update) => {
                changed |= update;
                if !matches!(clip.phase, Phase::Review(_)) || clip.player.is_some() {
                    tx.wake_after(Duration::from_millis(150));
                }
            }
            Err(error) => {
                note.clip = Err(error);
                changed = true;
            }
        }
    }
    l.composer.voice = Some(note);
    changed
}

fn discard(s: &mut Workspace) {
    let l = live_mut(s);
    if let Some(Note {
        owner,
        clip: Ok(clip),
    }) = l.composer.voice.take()
        && Some(&owner) == Draft::current(l).as_ref()
        && let Phase::Review(Some((start, added))) = clip.phase
    {
        edit(l, &owner, |editor| {
            let range = start..start + added.len();
            if editor.text.get(range.clone()) == Some(added.as_str()) {
                super::edit_span(editor, range, "");
            }
        });
    }
}

pub(crate) fn refresh(l: &mut Live) {
    l.composer.hex_available = audio::hex().is_ok();
}

pub(super) fn trigger(l: &Live, k: &Kit) -> Option<El> {
    (l.composer.hex_available && current(l).is_none()).then(|| {
        let mic = quiet_button(&MIC, "Record voice note")
            .on_press(|s: &mut Workspace| {
                let l = live_mut(s);
                if let Some(owner) = Draft::current(l) {
                    l.composer.voice = Some(Note {
                        owner,
                        clip: Clip::new(),
                    });
                }
            })
            .build(k)
            .w(32.)
            .key("voice-record")
            .help("Record voice note · Transcribe locally with Hex");
        ui::composer_control(mic, false, k)
    })
}

fn action(label: &str, key: &'static str, k: &Kit, apply: fn(&mut Clip)) -> El {
    ui::Button::new(label)
        .variant(ButtonVariant::GhostMuted)
        .on_press(move |s: &mut Workspace| {
            if let Some(Note { clip: Ok(clip), .. }) = &mut live_mut(s).composer.voice {
                apply(clip);
            }
        })
        .build(k)
        .h(24.)
        .px(8.)
        .key(key)
}

pub(super) fn review(l: &Live, k: &Kit) -> Option<El> {
    let note = current(l)?;
    let mut bar = row()
        .w_full()
        .center_y()
        .flex_wrap()
        .gap(5.)
        .key("voice-note");
    let error = match &note.clip {
        Err(error) => Some(*error),
        Ok(clip) => {
            let time = format!("{}:{:02}", clip.seconds / 60, clip.seconds % 60);
            let recording = matches!(clip.phase, Phase::Recording(..));
            let label = match clip.phase {
                Phase::Permission => "Waiting for microphone access…".into(),
                Phase::Recording(..) => format!("Recording · {time}"),
                Phase::Stopping(..) => "Stopping recording…".into(),
                Phase::Transcribing(..) => format!("Transcribing · {time}"),
                Phase::Review(_) => format!("Voice note · {time}"),
            };
            bar = bar
                .children(recording.then(|| ui::status_dot(k.c.danger.fg).a11y_hidden()))
                .child(ui::caption(label, k));
            if matches!(clip.phase, Phase::Recording(..)) {
                bar = bar.child(action("Stop recording", "voice-stop", k, Clip::stop));
            }
            if matches!(clip.phase, Phase::Transcribing(..) | Phase::Review(_)) {
                bar = bar.child(action(
                    if clip.player.is_some() {
                        "Stop playback"
                    } else {
                        "Play"
                    },
                    "voice-play",
                    k,
                    |clip| {
                        if clip.player.take().is_none() {
                            match audio::play(clip.dir.path()) {
                                Ok(player) => clip.player = Some(player),
                                Err(error) => clip.error = Some(error),
                            }
                        }
                    },
                ));
            }
            if matches!(clip.phase, Phase::Review(None)) {
                bar = bar.child(action("Retry", "voice-retry", k, Clip::transcribe));
            }
            clip.error
        }
    };
    Some(
        bar.children(error.map(|e| ui::caption(e, k).color(k.c.danger.fg).min_w(0.).shrink()))
            .child(
                quiet_button(&ui::TRASH, "Discard voice note")
                    .on_press(discard)
                    .build(k)
                    .key("voice-discard"),
            ),
    )
}
