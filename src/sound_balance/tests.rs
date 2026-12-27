//! Баланс на настоящих файлах: после него ролик звучит с заказанной громкостью.
use super::*;
use crate::editor::EditorController;
use crate::engine::automation::VOICE_LUFS;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, Speed, TrackKind, TrackState};
use crate::model::sound_care::{Ducking, RoleChoice, SoundRole, VoiceCare};
use crate::model::sound_mix::Volume;
use crate::model::time::{Time, TimeRange};
use crate::test_support::DirectEdits;
use media_engine::test_support::media;

const SECONDS: f64 = 24.0;

/// Кладёт звук на новую дорожку. Кто на ней — программа догадывается сама.
fn add(project: &mut Project, name: &str, wave: &str) {
    let input = format!("-f lavfi -i aevalsrc='{wave}':s=48000:d={SECONDS} -ac 2 -c:a pcm_f32le");
    add_file(project, name, &media(name, &input));
}

fn add_file(project: &mut Project, name: &str, path: &std::path::Path) {
    let length = Time::try_from_secs_f64(SECONDS).unwrap();
    let streams = MediaStreams::only(MediaKind::Audio);
    let spec = MediaSourceSpec::new(name, streams, length).with_path(path.to_str().unwrap());
    let source = project.add_source(spec).unwrap();
    let track = project.add_track(TrackKind::Audio, name);
    let range = TimeRange::new(Time::ZERO, length).unwrap();
    let (stream, speed) = (MediaKind::Audio, Speed::NORMAL);
    let clip = ClipSpec::media_stream(name, source, stream, range, Time::ZERO, speed);
    project.add_clip(track, clip).unwrap();
}

/// Тихий диктор: слова по полсекунды, фразы по четыре секунды.
fn add_voice(project: &mut Project) {
    let words = "0.02*sin(2*PI*300*t)*lt(mod(t,0.7),0.5)*lt(mod(t,8),4)";
    add(project, "balance-voice.wav", words);
}

fn add_loud_music(project: &mut Project) {
    let music = "0.4*sin(2*PI*440*t)+0.3*sin(2*PI*900*t)";
    add(project, "balance-music.wav", music);
}

fn montage(project: &Project) -> Montage<'_> {
    static NOTHING_HEARD: std::sync::LazyLock<Hearing> = std::sync::LazyLock::new(Hearing::default);
    static NOTHING_KNOWN: std::sync::LazyLock<Knowledge> =
        std::sync::LazyLock::new(Knowledge::default);
    Montage {
        document: project,
        knowledge: &NOTHING_KNOWN,
        revision: EditorController::new(Project::new(Default::default())).revision(),
        hearing: &NOTHING_HEARD,
        offline: HashSet::new(),
        shelves: Shelves::within("/nonexistent"),
    }
}

fn balanced(project: &Project, target: LoudnessTarget) -> Result<Balanced, Unbalanced> {
    let mut balancer = SoundBalancer::default();
    balancer.start(target, montage(project));
    let patience = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        if let Some(answer) = balancer.poll() {
            assert_eq!(balancer.progress(), None);
            return answer;
        }
        assert!(std::time::Instant::now() < patience, "расчёт не закончился");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn apply(project: &mut Project, balanced: &Balanced) {
    for command in &balanced.commands {
        match command.clone() {
            EditorCommand::SetClipVoiceCare { clip, care } => {
                project.set_clip_voice_care(clip, care).unwrap();
            }
            EditorCommand::SetTrackState { track, state } => {
                project.set_track_state(track, state).unwrap();
            }
            EditorCommand::EditProjectSettings { edits } => {
                project.edit_settings(&edits).unwrap();
            }
            other => panic!("баланс трогает только громкости: {other:?}"),
        }
    }
}

#[test]
fn a_quiet_voice_and_loud_music_come_out_as_ordered() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    add_loud_music(&mut project);
    for target in LoudnessTarget::ALL {
        let answer = balanced(&project, target).unwrap();
        let missing = answer.loudness() - target.lufs();
        assert!(missing.abs() < 0.5, "{target:?}: {}", answer.loudness());
        let mut done = project.clone();
        apply(&mut done, &answer);
        let [voice, music] = [0, 1].map(|index| &done.tracks()[index]);
        assert_eq!(voice.clips()[0].voice_care(), VoiceCare::EVEN);
        // Голос уже выровнен до своей громкости, дорожке остаётся стоять почти на нуле.
        assert!(voice.mix().volume.db().abs() < 1.5, "{:?}", voice.mix());
        assert!(!voice.mix().ducking.is_on());
        assert_eq!(music.mix().ducking, Ducking::USUAL);
        assert!(music.mix().volume.db() < -10.0, "{:?}", music.mix());
        let audio = done.settings().audio();
        assert_eq!(audio.ceiling(), Volume::from_db(-1.0));
        // Нажали второй раз: всё уже стоит как надо.
        assert_eq!(balanced(&done, target).unwrap().command(), None);
    }
}

#[test]
fn hand_made_choices_are_kept() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    add_loud_music(&mut project);
    let [voice, music] = [0, 1].map(|index| project.tracks()[index].id());
    let clip = project.tracks()[0].clips()[0].id();
    let care = VoiceCare::default().with_evenness(40.0);
    project.set_clip_voice_care(clip, care).unwrap();
    let ducking = Ducking::from_db(20.0);
    project
        .set_track_state(music, TrackState::Ducking(ducking))
        .unwrap();
    let answer = balanced(&project, LoudnessTarget::WebVideo).unwrap();
    apply(&mut project, &answer);
    let track = |id| {
        project
            .tracks()
            .iter()
            .find(|track| track.id() == id)
            .unwrap()
    };
    assert_eq!(track(voice).clips()[0].voice_care(), care);
    assert_eq!(track(music).mix().ducking, ducking);
}

/// Очистку голоса баланс не трогает и ровнять такой голос не забывает.
#[test]
fn cleaned_voice_is_evened_and_stays_cleaned() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    let clip = project.tracks()[0].clips()[0].id();
    let care = VoiceCare::default().with_cleaning(60.0);
    project.set_clip_voice_care(clip, care).unwrap();
    let answer = balanced(&project, LoudnessTarget::Podcast).unwrap();
    apply(&mut project, &answer);
    let heard = project.tracks()[0].clips()[0].voice_care();
    assert_eq!(heard, care.with_evenness(100.0));
}

/// Без голоса музыке не под чем лежать: меняется только общая громкость.
#[test]
fn music_alone_only_gets_the_right_loudness() {
    let mut project = Project::new(Default::default());
    add_loud_music(&mut project);
    let answer = balanced(&project, LoudnessTarget::Podcast).unwrap();
    assert!((answer.loudness() + 16.0).abs() < 0.3);
    assert!(matches!(
        answer.commands[..],
        [EditorCommand::EditProjectSettings { .. }]
    ));
}

/// Дорожку звуков баланс не ровняет, выключенную рукой — не включает.
#[test]
fn effects_and_silenced_tracks_are_left_alone() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    add_loud_music(&mut project);
    let music = project.tracks()[1].id();
    for state in [
        TrackState::Role(RoleChoice::Chosen(SoundRole::Effects)),
        TrackState::Muted(true),
    ] {
        let mut project = project.clone();
        project.set_track_state(music, state).unwrap();
        let answer = balanced(&project, LoudnessTarget::WebVideo).unwrap();
        let touched = answer.commands.iter().any(|command| {
            matches!(command, EditorCommand::SetTrackState { track, .. } if *track == music)
        });
        assert!(!touched, "{state:?}");
    }
}

#[test]
fn silence_is_an_honest_refusal() {
    let mut project = Project::new(Default::default());
    add(&mut project, "balance-silence.wav", "0");
    let answer = balanced(&project, LoudnessTarget::WebVideo);
    assert_eq!(answer, Err(Unbalanced::Silent));
}

#[test]
fn a_stopped_balance_never_answers() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    let mut balancer = SoundBalancer::default();
    balancer.start(LoudnessTarget::WebVideo, montage(&project));
    assert!(balancer.progress().is_some());
    balancer.stop();
    assert_eq!(balancer.progress(), None);
    assert_eq!(balancer.poll(), None);
}

/// Громкость голоса на дорожке — та, на которую рассчитана автоматика.
#[test]
fn the_voice_is_placed_by_its_own_loudness() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    let answer = balanced(&project, LoudnessTarget::Broadcast).unwrap();
    apply(&mut project, &answer);
    let expected = LoudnessTarget::Broadcast.lufs() - VOICE_LUFS;
    let master = project.settings().audio().master().db();
    assert!((master - expected).abs() < 0.3, "{master}");
}

/// Соло включают послушать одну дорожку: ровняется всё равно весь ролик.
#[test]
fn solo_does_not_change_the_answer() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    add_loud_music(&mut project);
    let usual = balanced(&project, LoudnessTarget::WebVideo).unwrap();
    let music = project.tracks()[1].id();
    project
        .set_track_state(music, TrackState::Solo(true))
        .unwrap();
    let soloed = balanced(&project, LoudnessTarget::WebVideo).unwrap();
    assert_eq!(soloed.commands, usual.commands);
}

/// Испорченный файл молчит и в плеере: остальное балансу он не портит.
#[test]
fn a_broken_file_does_not_stop_the_balance() {
    let mut project = Project::new(Default::default());
    add_loud_music(&mut project);
    let usual = balanced(&project, LoudnessTarget::WebVideo).unwrap();
    let broken =
        std::env::temp_dir().join(format!("fasticreator-broken-{}.wav", std::process::id()));
    std::fs::write(&broken, b"this is not a sound").unwrap();
    add_file(&mut project, "broken", &broken);
    let answer = balanced(&project, LoudnessTarget::WebVideo);
    std::fs::remove_file(&broken).unwrap();
    assert_eq!(answer.unwrap().commands, usual.commands);
}
