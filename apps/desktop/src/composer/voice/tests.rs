use super::*;
use crate::{
    live::live,
    tests::{advance, click, design_runtime, element, fill},
};
use caelum_core::application::Command;

#[test]
fn setup_is_replaced_by_the_microphone_when_hex_becomes_available() {
    let mut rt = design_runtime("composer-empty", (800., 620.));
    assert!(rt.find("voice-record").is_none());
    click(&mut rt, "composer-add");
    assert!(element(&rt, "voice-setup").focusable);
    rt.update(|s, _| live_mut(s).composer.hex_available = true);
    advance(&mut rt, 0.2);
    assert!(rt.find("voice-setup").is_none());
    assert!(rt.find("voice-record").is_some());
}

#[test]
fn hex_receives_a_file_and_only_its_stdout_is_inserted() {
    let mut rt = design_runtime("composer-empty", (800., 620.));
    let l = live_mut(&mut rt.state);
    let bin = tempfile::tempdir().unwrap();
    let hex = bin.path().join("test hex");
    // Executing a freshly written script can race with concurrent forks on Linux (ETXTBSY).
    let fixture = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/composer/voice/test-hex.sh"
    );
    std::os::unix::fs::symlink(fixture, &hex).unwrap();
    let mut clip = Clip::prepare(hex).unwrap();
    std::fs::write(clip.dir.path().join("note.wav"), b"recording").unwrap();
    clip.transcribe();
    assert_eq!(clip.error, None, "starting mock Hex");
    let owner = Draft::current(l).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !clip.tick(l, &owner).unwrap() {
        assert!(Instant::now() < deadline, "mock Hex did not exit");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(clip.error, None, "reading mock Hex transcript");
    assert_eq!(l.drafts[0].text, "A spoken prompt");
    assert!(!l.app.sessions[0].working());
}

#[test]
fn only_the_reviewed_text_is_sent_and_the_recording_is_released() {
    let mut rt = design_runtime("composer-empty", (800., 620.));
    rt.update(|s, _| {
        let l = live_mut(s);
        l.app.sessions[0].remote_id = Some("session".into());
        preview(l);
    });
    let l = live(&rt.state);
    let path = current(l)
        .unwrap()
        .clip
        .as_ref()
        .unwrap()
        .dir
        .path()
        .join("note.wav");
    std::fs::write(&path, b"private audio").unwrap();
    advance(&mut rt, 0.2);
    for key in ["voice-play", "voice-discard", "send"] {
        let e = element(&rt, key);
        assert!(
            e.rect
                .iter()
                .zip(e.visible)
                .all(|(a, b)| (*a - b).abs() < 1.)
        );
    }
    assert!(live(&rt.state).app.sessions[0].attachments.is_empty());
    fill(&mut rt, "live-draft-0", "Edited transcript");
    click(&mut rt, "send");
    assert!(!path.exists());
    assert!(
        live_mut(&mut rt.state).app.commands().iter().any(
            |(_, cmd)| matches!(cmd, Command::Send(_, text, ..) if text == "Edited transcript")
        )
    );
}

#[test]
fn discarding_on_home_preserves_typed_text() {
    let mut rt = design_runtime("home", (800., 620.));
    fill(&mut rt, "home-draft", "Résumé:");
    rt.update(|s, _| preview(live_mut(s)));
    advance(&mut rt, 0.2);
    assert_eq!(
        live(&rt.state).home.editor.text,
        "Résumé: Check the compact layout in both themes."
    );
    click(&mut rt, "voice-discard");
    assert_eq!(live(&rt.state).app.home.draft.text, "Résumé:");
    assert!(rt.find("voice-play").is_none());
}

#[test]
fn leaving_the_draft_rejects_a_late_transcript() {
    let mut rt = design_runtime("composer-empty", (800., 620.));
    let l = live_mut(&mut rt.state);
    let mut clip = Clip::prepare("/bin/echo".into()).unwrap();
    let path = clip.dir.path().to_owned();
    clip.transcribe();
    l.composer.voice = Some(Note {
        owner: Draft::Session(0),
        clip: Ok(clip),
    });
    assert!(busy(l));
    l.panels.screen = crate::panels::Screen::Home;
    advance(&mut rt, 0.2);
    assert!(!path.exists());
    assert!(live(&rt.state).home.editor.text.is_empty());
    assert!(live(&rt.state).drafts[0].text.is_empty());
}
