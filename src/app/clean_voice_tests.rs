//! Очистка голоса из инспектора: от щелчка мышью до того, что услышит зритель.
use super::editing_tests::{Window, seconds};
use super::random_edits_tests::drag;
use super::sound_tests::{add_sound, undo, window};
use crate::engine::shelves::Shelves;
use crate::engine::{
    automation::SoundAutomation, build_timeline, plan::PlaybackPlan,
    voice_cleaning::fake::FakeVoiceCleaning,
};
use crate::model::ids::ClipId;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, LinkPolicy, Project, Speed, TrackKind};
use crate::model::sound_care::VoiceCare;
use crate::model::time::{Time, TimeRange};
use crate::test_support::DirectEdits;
use crate::test_support::TempDir;
use egui::{Modifiers, Vec2, accesskit::Role};
use egui_kittest::kittest::Queryable as _;
use media_engine::{
    Neural,
    audio::AudioMixer,
    cleaning::{CleaningProgress, clean_now},
    error::EngineError,
    test_support::{gpu, media},
    time::MediaTime,
    timeline::Timeline,
};
use std::{collections::HashSet, sync::atomic::AtomicBool};

/// Окно, где выделен звуковой клип с голосом.
fn window_with_voice() -> (Window, ClipId) {
    let mut window = window();
    let track = add_sound(&mut window, "/media/voice.wav");
    let mut tracks = window.app().document().tracks().iter();
    let clip = tracks.find(|other| other.id() == track).unwrap().clips()[0].id();
    window.app().state.select_clip(clip);
    window.settle();
    (window, clip)
}

fn voices(window: &mut Window) -> FakeVoiceCleaning {
    window.app().fake_voices.clone()
}

/// Сила очистки, с которой клип играет движок.
fn strength(window: &mut Window, clip: ClipId) -> Option<f32> {
    let timeline = window.app().fake_playback().state().timeline.clone();
    let mut clips = timeline.audio_clips.iter();
    let clip = clips.find(|heard| heard.id == clip.value()).unwrap();
    clip.cleaning.as_ref().map(|cleaning| cleaning.strength)
}

fn is_shown(window: &Window, text: &str) -> bool {
    window.harness.query_by_label_contains(text).is_some()
}

/// Щёлкает по переключателю очистки.
fn switch(window: &mut Window) {
    let node = window
        .harness
        .get_by_role_and_label(Role::CheckBox, "Clean voice");
    node.click();
    window.settle();
}

/// Щелчок включает очистку, ползунок меняет силу и ничего не заказывает заново, а одна отмена
/// снимает одну правку.
#[test]
fn one_click_cleans_the_voice_and_the_slider_only_mixes() {
    let (mut window, clip) = window_with_voice();
    let voices = voices(&mut window);
    assert_eq!(strength(&mut window, clip), None);
    assert!(voices.state().wanted.is_empty());
    assert!(!is_shown(&window, "Clean strength"));
    switch(&mut window);
    assert_eq!(strength(&mut window, clip), Some(1.0));
    let wanted = voices.state().wanted.clone();
    assert_eq!(wanted.len(), 1);
    assert_eq!(wanted[0].clip, clip.value());
    assert_eq!(wanted[0].voice.source.to_str(), Some("/media/voice.wav"));

    let slider = window
        .harness
        .get_by_role_and_label(Role::Slider, "Clean strength")
        .rect();
    let start = slider.right_center() - Vec2::X * 2.0;
    drag(&mut window, start, &[slider.center()], Modifiers::NONE);
    let half = strength(&mut window, clip).unwrap();
    assert!((0.3..0.7).contains(&half), "{half}");
    assert_eq!(voices.state().wanted, wanted);
    undo(&mut window);
    assert_eq!(strength(&mut window, clip), Some(1.0));
    // До самого края: сила малая, но очистка не выключилась и ползунок на месте.
    let start = slider.right_center() - Vec2::X * 2.0;
    let beyond = slider.left_center() - Vec2::X * 40.0;
    drag(&mut window, start, &[beyond], Modifiers::NONE);
    assert_eq!(strength(&mut window, clip), Some(0.01));
    switch(&mut window);
    assert_eq!(strength(&mut window, clip), None);
    assert!(voices.state().wanted.is_empty());
}

/// Пока чистого звука нет, под переключателем видно, сколько готово, а о неудаче сказано словами.
#[test]
fn progress_and_failure_are_told_next_to_the_switch() {
    let (mut window, clip) = window_with_voice();
    let voices = voices(&mut window);
    switch(&mut window);
    let mut tell = |progress| {
        voices.state().progress.insert(clip, progress);
        window.settle();
        ["Cleaning the voice: 42%", "File not found: voice.wav"].map(|text| is_shown(&window, text))
    };
    assert_eq!(tell(CleaningProgress::Working(0.429)), [true, false]);
    let missing = EngineError::SourceMissing("/media/voice.wav".into());
    assert_eq!(tell(CleaningProgress::Failed(missing)), [false, true]);
    assert_eq!(tell(CleaningProgress::Ready), [false, false]);
}

/// Голос внутри составного клипа чистится, даже когда открыт внешний монтаж.
#[test]
fn voice_inside_a_compound_clip_is_cleaned_too() {
    let (mut window, clip) = window_with_voice();
    switch(&mut window);
    let document = window.app().document().clone();
    let mut folded = document;
    folded
        .fold_into_compound(&[clip], LinkPolicy::PreserveLinks)
        .unwrap();
    let needs = timeline_of(&folded, &Shelves::within("unused")).voices_to_clean(MediaTime::ZERO);
    assert_eq!(needs.len(), 1);
    assert_eq!(needs[0].clip, clip.value());
}

fn timeline_of(project: &Project, shelf: &Shelves) -> Timeline {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        shelf,
        &Default::default(),
    )
}

/// Весь путь на настоящих файлах и настоящей сети, тот же, что у экспорта: шум клипа, который
/// велели очистить, уходит, а с выключенной очисткой остаётся как был.
#[test]
fn cleaned_clip_is_really_quieter_for_the_listener() {
    let hiss = media(
        "app-hiss.wav",
        "-f lavfi -i anoisesrc=r=48000:a=0.1:d=5:seed=3 -ac 2 -c:a pcm_f32le",
    );
    let mut project = Project::new(Default::default());
    let spec = MediaSourceSpec::new("hiss", MediaStreams::only(MediaKind::Audio), seconds(5.0));
    let source = project
        .add_source(spec.with_path(hiss.to_str().unwrap()))
        .unwrap();
    let track = project.add_track(TrackKind::Audio, "A1");
    let range = TimeRange::new(Time::ZERO, seconds(5.0)).unwrap();
    let (stream, speed) = (MediaKind::Audio, Speed::NORMAL);
    let spec = ClipSpec::media_stream("hiss", source, stream, range, Time::ZERO, speed);
    let clip = project.add_clip(track, spec).unwrap();
    let folder = TempDir::new("clean-voice");
    let shelf = Shelves::within(folder.path());
    let loudness = |project: &Project| {
        let timeline = timeline_of(project, &shelf);
        let needs = timeline.voices_to_clean(MediaTime::ZERO);
        let neural = Neural::start(gpu(), || {}).unwrap();
        clean_now(&neural, &needs, &AtomicBool::new(false), &mut |_| {}).unwrap();
        let mut heard = vec![0.0; 48_000 * 2];
        let rate = i64::from(timeline.audio.sample_rate);
        let issues = AudioMixer::new().mix(&timeline, timeline.audio, 2 * rate, &mut heard);
        assert_eq!(issues, vec![]);
        let power: f32 = heard.iter().map(|sample| sample * sample).sum();
        10.0 * (power / heard.len() as f32).log10()
    };
    let noisy = loudness(&project);
    let care = VoiceCare::default().with_cleaning(100.0);
    project.set_clip_voice_care(clip, care).unwrap();
    let clean = loudness(&project);
    assert!(clean < noisy - 15.0, "было {noisy:.1}, стало {clean:.1} дБ");
}
