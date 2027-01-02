//! Баланс на настоящих файлах: после него ролик звучит с заказанной громкостью.
use super::*;
use crate::automation::{Hearing, TrackRoles, VOICE_LUFS};
use crate::editor::EditorCommand;
use crate::model::ids::TrackId;
use crate::model::knowledge::Knowledge;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::Project;
use crate::model::project::{ClipSpec, Speed, TrackKind, TrackState};
use crate::model::sound_care::{Ducking, LoudnessTarget, RoleChoice, SoundRole, VoiceCare};
use crate::model::sound_mix::Volume;
use crate::model::time::{Time, TimeRange};
use crate::plan::PlaybackPlan;
use crate::shelves::Shelves;
use crate::test_support::DirectEdits;
use media_engine::{error::EngineError, test_support::media};
use std::{
    collections::{BTreeSet, HashSet},
    sync::atomic::{AtomicBool, AtomicUsize},
};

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

fn montage(project: &Project) -> Montage {
    Montage {
        document: project.clone(),
        knowledge: Knowledge::default(),
        offline: HashSet::new(),
        shelves: Shelves::within("/nonexistent"),
    }
}

fn balanced(project: &Project, target: LoudnessTarget) -> Result<Balanced, Unbalanced> {
    let (goes_on, told) = (|| false, Mutex::new(Vec::new()));
    let tell = |share| told.lock().unwrap().push(share);
    let watch = Watch::new(&goes_on, &tell);
    let answer = balance(
        montage(project),
        target.lufs(),
        &mut Hearing::default(),
        &watch,
    );
    // Доля растёт и за единицу не уходит, а закончить можно и раньше: проверок громкости бывает меньше, чем обещали.
    let told = told.into_inner().unwrap();
    assert!(told.iter().all(|share| (0.0..=1.0).contains(share)));
    assert!(told.last() >= told.first(), "{told:?}");
    answer
}

fn apply(project: &mut Project, balanced: &Balanced) {
    for command in balanced.settings.commands_for(project) {
        match command {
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
        let missing = answer.loudness - target.lufs();
        assert!(missing.abs() < 0.5, "{target:?}: {}", answer.loudness);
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
        assert_eq!(
            balanced(&done, target)
                .unwrap()
                .settings
                .commands_for(&done),
            []
        );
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
    assert!((answer.loudness + 16.0).abs() < 0.3);
    assert!(matches!(
        answer.settings.commands_for(&project)[..],
        [EditorCommand::EditProjectSettings { .. }]
    ));
}

/// О чём баланс говорит «поставлю», то он и ставит, ни настройкой больше. А пока файлов не слушали, он вправе ответить «может быть», но не «не трону».
#[test]
fn what_it_says_beforehand_is_what_it_sets() {
    type Change = (&'static str, fn(&mut Project, TrackId, TrackId));
    let cases: [Change; 10] = [
        ("как есть", |_, _, _| ()),
        ("одна музыка", |project, voice, _| {
            let role = TrackState::Role(RoleChoice::Chosen(SoundRole::Music));
            project.set_track_state(voice, role).unwrap();
        }),
        (
            "музыку назвали звуками",
            |project, _, music| {
                let role = TrackState::Role(RoleChoice::Chosen(SoundRole::Effects));
                project.set_track_state(music, role).unwrap();
            },
        ),
        ("голос выключен", |project, voice, _| {
            project
                .set_track_state(voice, TrackState::Muted(true))
                .unwrap();
        }),
        ("музыки не слышно", |project, _, music| {
            let silent = TrackState::Volume(Volume::SILENT);
            project.set_track_state(music, silent).unwrap();
        }),
        (
            "музыка уже уступает",
            |project, _, music| {
                let deep = TrackState::Ducking(Ducking::from_db(20.0));
                project.set_track_state(music, deep).unwrap();
            },
        ),
        (
            "голос ровняли рукой",
            |project, voice, _| {
                let clip = project.track(voice).unwrap().clips()[0].id();
                let care = VoiceCare::default().with_evenness(40.0);
                project.set_clip_voice_care(clip, care).unwrap();
            },
        ),
        ("дорожка закрыта", |project, voice, _| {
            project
                .set_track_state(voice, TrackState::Lock(true))
                .unwrap();
        }),
        (
            "слушают одну музыку",
            |project, _, music| {
                project
                    .set_track_state(music, TrackState::Solo(true))
                    .unwrap();
            },
        ),
        ("звуков нет вовсе", |project, voice, music| {
            for track in [voice, music] {
                let role = TrackState::Role(RoleChoice::Chosen(SoundRole::Effects));
                project.set_track_state(track, role).unwrap();
            }
        }),
    ];
    for (what, change) in cases {
        let mut project = Project::new(Default::default());
        add_voice(&mut project);
        add_loud_music(&mut project);
        let [voice, music] = [0, 1].map(|index| project.tracks()[index].id());
        for track in [voice, music] {
            // Ни одну из них баланс сюда не поставил бы.
            let volume = TrackState::Volume(Volume::from_db(-3.3));
            project.set_track_state(track, volume).unwrap();
        }
        change(&mut project, voice, music);
        let mut hearing = Hearing::default();
        let (goes_on, tell) = (|| false, |_| ());
        let watch = Watch::new(&goes_on, &tell);
        let answer = balance(montage(&project), -14.0, &mut hearing, &watch).unwrap();
        let commands = answer.settings.commands_for(&project).into_iter();
        let set: BTreeSet<String> = commands
            .filter_map(|command| match command {
                EditorCommand::SetClipVoiceCare { clip, .. } => Some(format!("{clip:?}")),
                EditorCommand::SetTrackState { track, state } => Some(match state {
                    TrackState::Volume(_) => format!("{track:?}"),
                    other => format!("{track:?} {}", matches!(other, TrackState::Ducking(_))),
                }),
                _ => None,
            })
            .collect();
        let plan = PlaybackPlan::snapshot(&project).unwrap();
        let says = |hearing: &Hearing, least: Reach| -> BTreeSet<String> {
            let said = Reached::in_montage(&project, &TrackRoles::of(&plan, hearing));
            let tracks = said.tracks.iter().flat_map(|own| {
                let volume = (own.volume, format!("{:?}", own.track));
                [volume, (own.ducking, format!("{:?} true", own.track))]
            });
            let voices = said.voices.iter();
            let voices = voices.map(|(clip, reach)| (*reach, format!("{clip:?}")));
            let all = tracks.chain(voices).filter(|(reach, _)| *reach >= least);
            all.map(|(_, name)| name).collect()
        };
        assert_eq!(says(&hearing, Reach::Sets), set, "{what}");
        assert_eq!(says(&hearing, Reach::MaySet), set, "{what}: всё услышано");
        let unheard = says(&Hearing::default(), Reach::MaySet);
        assert!(unheard.is_superset(&set), "{what}: {unheard:?} {set:?}");
    }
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
        let commands = answer.settings.commands_for(&project);
        let touched = commands.iter().any(|command| {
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

/// Велели остановиться посреди сведения — ответа нет, каким бы близким он ни был.
#[test]
fn a_stopped_balance_never_answers() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    let is_stopped = AtomicBool::new(false);
    let stop = |_| is_stopped.store(true, Ordering::Relaxed);
    let should_stop = || is_stopped.load(Ordering::Relaxed);
    let watch = Watch::new(&should_stop, &stop);
    let target = LoudnessTarget::WebVideo;
    let answer = balance(
        montage(&project),
        target.lufs(),
        &mut Hearing::default(),
        &watch,
    );
    assert_eq!(answer, Err(Unbalanced::Failed(EngineError::Cancelled)));
}

/// Файлы слушают один раз: услышанное остаётся тому, кто позвал.
#[test]
fn what_was_heard_is_kept_for_the_next_time() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    let (goes_on, tell) = (|| false, |_| ());
    let mut hearing = Hearing::default();
    let target = LoudnessTarget::WebVideo;
    let mut again = || {
        let watch = Watch::new(&goes_on, &tell);
        balance(montage(&project), target.lufs(), &mut hearing, &watch).unwrap();
        hearing.version()
    };
    let first = again();
    assert!(first > 0);
    assert_eq!(again(), first);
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
    assert_eq!(soloed.settings, usual.settings);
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
    assert_eq!(answer.unwrap().settings, usual.settings);
}

/// Пока считали, документ ушёл вперёд. Настройки ложатся на нынешний: чего нет, то пропускают, тронутое рукой не трогают, а соседнее остаётся как есть.
#[test]
fn the_answer_suits_the_document_of_today() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    add_loud_music(&mut project);
    let answer = balanced(&project, LoudnessTarget::WebVideo).unwrap();
    let [voice, music] = [0, 1].map(|index| project.tracks()[index].id());
    let clip = project.tracks()[0].clips()[0].id();
    let touches = |project: &Project| {
        let commands = answer.settings.commands_for(project);
        let is_clip = |own: &EditorCommand| matches!(own, EditorCommand::SetClipVoiceCare { .. });
        let is_music = |own: &EditorCommand| matches!(own, EditorCommand::SetTrackState { track, .. } if *track == music);
        (commands.iter().any(is_clip), commands.iter().any(is_music))
    };
    assert_eq!(touches(&project), (true, true));

    let mut locked = project.clone();
    locked
        .set_track_state(voice, TrackState::Lock(true))
        .unwrap();
    assert_eq!(touches(&locked), (false, true));

    let mut by_hand = project.clone();
    let care = VoiceCare::default().with_evenness(40.0);
    by_hand.set_clip_voice_care(clip, care).unwrap();
    assert_eq!(touches(&by_hand), (false, true));

    let mut without_music = Project::new(Default::default());
    add_voice(&mut without_music);
    assert_eq!(touches(&without_music), (true, false));
    apply(&mut without_music, &answer);
}

/// Пока слушают файлы, доли ещё нет, а длиться это может минуты. Не пора ли бросить, спрашивают и тогда, причём часто: по этим вопросам видно, что
/// расчёт жив, и по ним же он останавливается.
#[test]
fn listening_asks_whether_to_stop_all_along() {
    let mut project = Project::new(Default::default());
    add_voice(&mut project);
    let asked_before_first_share = AtomicUsize::new(0);
    let has_told = AtomicBool::new(false);
    let ask = || {
        let is_early = !has_told.load(Ordering::Relaxed);
        asked_before_first_share.fetch_add(usize::from(is_early), Ordering::Relaxed);
        false
    };
    let tell = |_| has_told.store(true, Ordering::Relaxed);
    let target = LoudnessTarget::WebVideo.lufs();
    let hearing = &mut Hearing::default();
    balance(montage(&project), target, hearing, &Watch::new(&ask, &tell)).unwrap();
    let asked = asked_before_first_share.into_inner();
    assert!(asked > 10, "за весь файл спросили {asked} раз");

    let hearing = &mut Hearing::default();
    let nobody_waits = Watch::new(&|| true, &|_| panic!("доли у брошенного нет"));
    let answer = balance(montage(&project), target, hearing, &nobody_waits);
    assert_eq!(answer, Err(Unbalanced::Failed(EngineError::Cancelled)));
    assert_eq!(hearing.version(), 0, "файл дослушивать не стали");
}
