//! Движение под инструмент в живом окне: ноты слушает настоящий граф, а клип прыгает под удар.
use super::{
    creative_tests::cut_video_app,
    editing_tests::Window,
    motion_tests::{add, drawn, motions},
};
use crate::test_support::performed;
use crate::{
    editor::DocumentOrigin,
    model::{ear::EarSource, ids::ClipId, motion::MotionPlace},
};
use serde_json::json;
use std::time::{Duration, Instant};

fn settle_heard(window: &mut Window) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let document = window.app().controller.known();
        if document.unheard_sounds(document.knowledge()).is_empty() {
            break;
        }
        assert!(Instant::now() < deadline, "инструмент так и не послушан");
        std::thread::sleep(Duration::from_millis(5));
        window.harness.step();
    }
    window.settle();
}

#[test]
fn a_clip_jumps_with_a_drum_and_follows_its_notes() {
    let (app, clips) = cut_video_app();
    let clip: ClipId = clips[0];
    let project = performed(
        app.document(),
        json!([{"op": "instrument.place", "input": {"new": {
            "name": "Барабан", "sound": {"name": "drum"}, "values": {"decay": 0.2},
            "timeline": {"start": "0s", "end": "8s"},
            "plays": {"notes": {"length": "1s", "repeats": "round", "notes": [
                {"from": "0s", "to": "0.1s", "pitch": 33}]}}}}}]),
    )
    .document;
    let track = project.tracks().iter().find(|track| {
        let mut clips = track.clips().iter();
        clips.any(|clip| clip.performance().is_some())
    });
    let (track, drum) = track
        .map(|track| (track.id(), track.clips()[0].clone()))
        .unwrap();
    let mut window = Window::new();
    window.app().replace_document(project, DocumentOrigin::New);
    window.app().state.select_clip(clip);
    window.settle();
    add(&mut window, MotionPlace::During, "Follow sound");
    settle_heard(&mut window);
    let kind = motions(&mut window, clip)[0].kind().clone();
    assert_eq!(kind.ear().unwrap().from, EarSource::Track(track));
    let growth = |window: &mut Window, at: f64| drawn(window, at).scale_x - 1.0;
    assert!(growth(&mut window, 1.03) > 0.08);
    assert!(growth(&mut window, 1.7).abs() < 0.02);

    // Ноту передвинули на полсекунды: её слушают заново, и клип прыгает уже там.
    let document = window.app().document().clone();
    let note = document.played_notes(&drum)[0].note;
    let (pattern, _) = drum.performance().unwrap().pattern().unwrap();
    let moved = performed(
        &document,
        json!([{"op": "pattern.edit_notes", "input": {
            "pattern": protocol::ObjectId::Pattern(pattern.value()).to_string(),
            "notes": [{"change": {
                "note": protocol::ObjectId::Note(note.value()).to_string(),
                "change": {"from": "0.5s", "to": "0.6s"}}}]}}]),
    )
    .document;
    window.app().replace_document(moved, DocumentOrigin::New);
    window.settle();
    settle_heard(&mut window);
    assert!(growth(&mut window, 1.53) > 0.08);
    assert!(growth(&mut window, 1.2).abs() < 0.02);
}
