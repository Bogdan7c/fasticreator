//! Отсчёт перед записью голоса и живая волна дубля.
use super::{Evidence, evidence, harness_with, settle};
use crate::app::EditorApp;
use crate::model::fixtures::FixtureId;
use crate::state::player::TransportAction;
use crate::state::voice::{PEAKS_PER_SECOND, VoiceStage};
use crate::test_support::TempDir;
use egui::{Key, Vec2};
use egui_kittest::{Harness, kittest::Queryable as _};
use media_engine::recording::RecordingPhase;

const SPEECH_SECONDS: f64 = 9.0;

pub(super) fn gallery(mode: Evidence) {
    let settings = "version = 2\ntheme = \"dark\"\n";
    let mut ui = harness_with(FixtureId::Demo, Vec2::new(1360.0, 780.0), settings);
    let folder = TempDir::new("voice-picture");
    let app = ui.state_mut();
    app.data_folder = Some(folder.path().to_owned());
    app.apply_transport_action(TransportAction::GoToStart);
    let microphone = app.fake_microphone.clone();
    for _ in 0..4 {
        ui.get_by_label("Zoom in").click();
        settle(&mut ui);
    }
    ui.key_press(Key::R);
    ui.step();
    microphone.state().phase = RecordingPhase::Recording;
    ui.run_steps(3);
    evidence(&mut ui, "voice-countdown", mode);

    // Речь: слоги разной силы с паузами между фразами.
    let speech = |index: usize| {
        let at = index as f32 / 50.0;
        let phrase = if at % 1.7 < 1.3 { 1.0 } else { 0.02 };
        phrase * (0.25 + 0.6 * (at * 9.0).sin().abs() * (at * 2.3).cos().abs())
    };
    let clock = |ui: &Harness<'_, EditorApp>| ui.ctx.input(|input| input.time);
    // Отсчёт и ещё несколько секунд речи.
    let begun = clock(&ui);
    while clock(&ui) < begun + 3.0 + SPEECH_SECONDS {
        let heard = ((clock(&ui) - begun) * f64::from(PEAKS_PER_SECOND)) as usize;
        microphone.state().peaks = (0..heard).map(speech).collect();
        ui.step();
    }
    let voice = ui.state().state.voice.as_ref().unwrap();
    assert!(matches!(voice.stage, VoiceStage::Recording(_)));
    evidence(&mut ui, "voice-recording", mode);
    ui.key_press(Key::Escape);
    settle(&mut ui);
}
