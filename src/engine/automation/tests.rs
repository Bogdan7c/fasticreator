//! Автоматика от документа и услышанного до кривых, которые получает движок.
use super::*;
use crate::engine::build_timeline;
use crate::engine::shelves::Shelves;
use crate::model::ids::MediaId;
use crate::model::keyframe::StyleParameter;
use crate::model::media::{MediaKind, MediaSourceSpec, MediaStreams};
use crate::model::project::{ClipSpec, LinkPolicy, Project, SequenceId, Speed, TrackState};
use crate::model::settings::ProjectSettings;
use crate::model::sound_care::{Ducking, RoleChoice, VoiceCare};
use crate::model::sound_mix::Volume;
use crate::model::time::{Time, TimeRange};
use crate::test_support::DirectEdits;
use media_engine::analysis::LoudnessProfile;
use media_engine::audio::AudioMixer;
use media_engine::test_support::media;
use std::collections::HashSet;
use std::sync::atomic::AtomicBool;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Каждое число — громкость одной секунды файла.
fn profile(levels: &[f32]) -> LoudnessProfile {
    let repeat = LoudnessProfile::STEPS_PER_SECOND as usize;
    LoudnessProfile::new(
        levels
            .iter()
            .flat_map(|level| [*level].repeat(repeat))
            .collect(),
    )
}

/// Диктор говорит с 2-й по 4-ю секунду и с 8-й по 10-ю, музыка звучит сплошь.
struct Studio {
    project: Project,
    hearing: Hearing,
    voice: MediaId,
    voice_track: TrackId,
    music_track: TrackId,
}

const SPOKEN: [f32; 12] = [
    -70.0, -70.0, -24.0, -24.0, -70.0, -70.0, -70.0, -70.0, -30.0, -30.0, -70.0, -70.0,
];

impl Studio {
    fn new() -> Self {
        let mut project = Project::new(ProjectSettings::default());
        let mut hearing = Hearing::default();
        let mut source = |project: &mut Project, name: &str, levels: &[f32]| {
            let streams = MediaStreams::only(MediaKind::Audio);
            let spec = MediaSourceSpec::new(name, streams, seconds(levels.len() as f64));
            let media = project.add_source(spec).unwrap();
            let content = project.media_source(media).unwrap().content_key();
            hearing.learn(content, &profile(levels));
            media
        };
        let voice = source(&mut project, "voice.wav", &SPOKEN);
        let music = source(&mut project, "music.mp3", &[-12.0; 30]);
        let mut studio = Self {
            voice_track: project.add_track(TrackKind::Audio, "A1"),
            music_track: project.add_track(TrackKind::Audio, "A2"),
            project,
            hearing,
            voice,
        };
        studio.put(studio.voice_track, voice, 0.0, 12.0);
        studio.put(studio.music_track, music, 0.0, 30.0);
        studio.set(studio.music_track, TrackState::Ducking(Ducking::USUAL));
        studio
    }

    fn put(&mut self, track: TrackId, media: MediaId, start: f64, length: f64) -> ClipId {
        let at = TimeRange::new(seconds(start), seconds(start + length)).unwrap();
        let (stream, speed) = (MediaKind::Audio, Speed::NORMAL);
        let spec = ClipSpec::media_stream("clip", media, stream, at, Time::ZERO, speed);
        self.project.add_clip(track, spec).unwrap()
    }

    fn set(&mut self, track: TrackId, state: TrackState) {
        self.project.set_track_state(track, state).unwrap();
    }

    fn voice_clip(&self) -> ClipId {
        let mut tracks = self.project.tracks().iter();
        let track = tracks.find(|track| track.id() == self.voice_track);
        track.unwrap().clips()[0].id()
    }

    fn automation(&self) -> SoundAutomation {
        let plan = PlaybackPlan::snapshot(&self.project).unwrap();
        SoundAutomation::of(&plan, &self.hearing)
    }

    /// Насколько музыка убавлена в эти секунды, в целых децибелах.
    fn ducked_at<const N: usize>(&self, moments: [f64; N]) -> [i32; N] {
        let curve = self.automation().ducking(self.music_track);
        moments.map(|at| curve.db_at(MediaTime::from_secs_f64(at)).round() as i32)
    }
}

#[test]
fn music_goes_down_before_the_first_word_and_returns_after_the_last() {
    let studio = Studio::new();
    let heard = studio.ducked_at([1.0, 2.0, 3.0, 4.2, 6.0, 7.6, 8.0, 10.2, 12.0, 29.0]);
    assert_eq!(heard, [0, -12, -12, -12, 0, 0, -12, -12, 0, 0]);
}

/// Весь путь экспорта на настоящих файлах: послушать, построить кривые, свести. Во время слов
/// музыка тише ровно на глубину приглушения.
#[test]
fn exported_music_really_gives_way_to_real_speech() {
    // «Слова» — низкий тон с паузами, музыка — ровный высокий: их легко разделить по частоте.
    let voice = media(
        "ducking-voice.wav",
        "-f lavfi -i aevalsrc='0.2*sin(2*PI*200*t)*(between(t,2,4)+between(t,8,10))':s=48000:d=12 -ac 2 -c:a pcm_f32le",
    );
    let music = media(
        "ducking-music.wav",
        "-f lavfi -i aevalsrc=0.2*sin(2*PI*3000*t):s=48000:d=12 -ac 2 -c:a pcm_f32le",
    );
    let mut project = Project::new(ProjectSettings::default());
    let at = TimeRange::new(Time::ZERO, seconds(12.0)).unwrap();
    let tracks = [voice, music].map(|path| {
        let streams = MediaStreams::only(MediaKind::Audio);
        let spec = MediaSourceSpec::new("sound", streams, seconds(12.0));
        let source = project.add_source(spec.with_path(path.to_str().unwrap()));
        let track = project.add_track(TrackKind::Audio, "A");
        let (stream, media, speed) = (MediaKind::Audio, source.unwrap(), Speed::NORMAL);
        let clip = ClipSpec::media_stream("clip", media, stream, at, Time::ZERO, speed);
        project.add_clip(track, clip).unwrap();
        track
    });
    project
        .set_track_state(tracks[1], TrackState::Ducking(Ducking::USUAL))
        .unwrap();
    let plan = PlaybackPlan::snapshot(&project).unwrap();
    let hearing = listen_to(&plan, &AtomicBool::new(false)).unwrap();
    let automation = SoundAutomation::of(&plan, &hearing);
    let timeline = build_timeline(
        &plan,
        &HashSet::new(),
        &automation,
        &Shelves::within("unused"),
        &Default::default(),
    );
    let rate = timeline.audio.sample_rate as usize;
    let mut heard = vec![0.0; rate * 12 * 2];
    let issues = AudioMixer::new().mix(&timeline, timeline.audio, 0, &mut heard);
    assert_eq!(issues, vec![]);
    // Размах тона 3000 Гц в эту секунду.
    let music_at = |second: f64| {
        let first = (second * rate as f64) as usize;
        let (mut sine, mut cosine) = (0.0, 0.0);
        for index in 0..rate / 2 {
            let turn = std::f64::consts::TAU * 3000.0 * index as f64 / rate as f64;
            let sample = f64::from(heard[(first + index) * 2]);
            sine += sample * turn.sin();
            cosine += sample * turn.cos();
        }
        f64::hypot(sine, cosine)
    };
    for (quiet, loud) in [(2.5, 0.5), (8.7, 6.0)] {
        let depth = 20.0 * (music_at(quiet) / music_at(loud)).log10();
        assert!((depth + 12.0).abs() < 0.2, "{quiet}: {depth}");
    }
}

#[test]
fn roles_follow_the_sound_until_someone_chooses() {
    let mut studio = Studio::new();
    let (voice, music) = (studio.voice_track, studio.music_track);
    let found = studio.automation();
    assert_eq!(found.role(voice), Some(SoundRole::Voice));
    assert_eq!(found.role(music), Some(SoundRole::Music));
    let empty = studio.project.add_track(TrackKind::Audio, "A3");
    assert_eq!(studio.automation().role(empty), None);
    // Дорожку назвали музыкой: уступать ей уже не нужно.
    studio.set(
        voice,
        TrackState::Role(RoleChoice::Chosen(SoundRole::Music)),
    );
    assert_eq!(studio.ducked_at([3.0]), [0]);
}

/// Пока файл не прослушан, музыка просто играет, а программа знает, чего ей не хватает.
#[test]
fn an_unheard_file_is_named_and_changes_nothing() {
    let mut studio = Studio::new();
    studio.hearing = Hearing::default();
    let plan = PlaybackPlan::snapshot(&studio.project).unwrap();
    let unheard = studio.hearing.unheard(&plan);
    assert_eq!(unheard.len(), 2);
    assert_eq!(unheard[0].media(), studio.voice);
    assert_eq!(studio.ducked_at([3.0]), [0]);
}

#[test]
fn only_speech_that_is_heard_counts() {
    for state in [TrackState::Muted(true), TrackState::Volume(Volume::SILENT)] {
        let mut studio = Studio::new();
        studio.set(studio.voice_track, state);
        assert_eq!(studio.ducked_at([3.0]), [0], "{state:?}");
    }
    let mut studio = Studio::new();
    let clip = [studio.voice_clip()];
    let alone = LinkPolicy::PreserveLinks;
    studio
        .project
        .set_clips_enabled(&clip, false, alone)
        .unwrap();
    assert_eq!(studio.ducked_at([3.0]), [0]);
}

#[test]
fn ducking_follows_the_clip_wherever_and_however_it_plays() {
    let mut studio = Studio::new();
    let clip = studio.voice_clip();
    // Вдвое быстрее: слова звучат с 1-й по 2-ю секунду и с 4-й по 5-ю.
    let speed = Speed::from_multiplier(2.0).unwrap();
    studio.project.set_clip_speed(clip, speed.into()).unwrap();
    assert_eq!(studio.ducked_at([0.5, 1.5, 4.5, 8.0]), [0, -12, -12, 0]);
    // Назад: вторая фраза звучит первой.
    let mut studio = Studio::new();
    let clip = [studio.voice_clip()];
    let links = LinkPolicy::PreserveLinks;
    studio
        .project
        .set_clips_reversed(&clip, true, links)
        .unwrap();
    assert_eq!(studio.ducked_at([1.0, 3.0, 6.3, 9.0]), [0, -12, 0, -12]);
}

/// Диктора спрятали в составной клип — музыка снаружи по-прежнему ему уступает.
#[test]
fn speech_inside_a_compound_clip_ducks_music_outside() {
    let mut studio = Studio::new();
    let before = studio.ducked_at([1.0, 3.0, 6.0, 9.0]);
    let clip = [studio.voice_clip()];
    let links = LinkPolicy::PreserveLinks;
    studio.project.fold_into_compound(&clip, links).unwrap();
    assert_eq!(studio.ducked_at([1.0, 3.0, 6.0, 9.0]), before);
}

/// Музыку свернули без диктора: приглушение осталось на дорожке составного клипа, а внутри
/// снято, чтобы не сработать дважды.
#[test]
fn folded_music_still_gives_way() {
    let mut studio = Studio::new();
    let music = |project: &Project, track: TrackId| {
        let mut tracks = project.tracks().iter();
        tracks.find(|other| other.id() == track).unwrap().clips()[0].id()
    };
    let clip = [music(&studio.project, studio.music_track)];
    let links = LinkPolicy::PreserveLinks;
    let folded = studio.project.fold_into_compound(&clip, links).unwrap();
    let mut tracks = studio.project.tracks().iter();
    let holder = tracks.find(|track| track.clip(folded.clips[0]).is_some());
    studio.music_track = holder.unwrap().id();
    assert_eq!(studio.ducked_at([1.0, 3.0, 9.0]), [0, -12, -12]);
    let inside = SequenceId::Compound(folded.compound);
    let inside = studio.project.montage(inside).unwrap();
    assert!(
        inside
            .tracks()
            .iter()
            .all(|track| !track.mix().ducking.is_on())
    );
}

#[test]
fn levelling_makes_both_phrases_equally_loud() {
    let mut studio = Studio::new();
    let clip = studio.voice_clip();
    assert!(studio.automation().levelling(clip).is_flat());
    let heard = |studio: &Studio, at: f64| {
        let curve = studio.automation().levelling(clip);
        SPOKEN[at as usize] + curve.db_at(MediaTime::from_secs_f64(at))
    };
    studio
        .project
        .set_clip_voice_care(clip, VoiceCare::EVEN)
        .unwrap();
    for at in [3.0, 9.0] {
        let loudness = heard(&studio, at);
        assert!(
            (loudness - VOICE_LUFS as f32).abs() < 1.0,
            "{at}: {loudness}"
        );
    }
    // Вполсилы — ровно половина поправки.
    let full = heard(&studio, 9.0) - SPOKEN[9];
    let half = VoiceCare::default().with_evenness(50.0);
    studio.project.set_clip_voice_care(clip, half).unwrap();
    assert!((heard(&studio, 9.0) - SPOKEN[9] - full / 2.0).abs() < 0.01);
    // Вторая половина после разреза ровняется так же, как до него.
    studio
        .project
        .set_clip_voice_care(clip, VoiceCare::EVEN)
        .unwrap();
    let links = LinkPolicy::PreserveLinks;
    studio
        .project
        .split_clips(&[clip], seconds(6.0), links)
        .unwrap();
    let mut tracks = studio.project.tracks().iter();
    let track = tracks
        .find(|track| track.id() == studio.voice_track)
        .unwrap();
    let right = studio.automation().levelling(track.clips()[1].id());
    assert!((right.db_at(MediaTime::from_secs_f64(3.0)) - full).abs() < 0.3);
}

/// Выключенный диктор внутри составного клипа не делает голосом музыку рядом с ним.
#[test]
fn a_muted_voice_inside_a_compound_does_not_count() {
    let mut studio = Studio::new();
    let clips: Vec<_> = studio
        .project
        .tracks()
        .iter()
        .map(|track| track.clips()[0].id())
        .collect();
    studio.set(studio.voice_track, TrackState::Muted(true));
    let links = LinkPolicy::PreserveLinks;
    let folded = studio.project.fold_into_compound(&clips, links).unwrap();
    let mut tracks = studio.project.tracks().iter();
    let holder = tracks.find(|track| track.clip(folded.clips[0]).is_some());
    let holder = holder.unwrap().id();
    assert_eq!(studio.automation().role(holder), Some(SoundRole::Music));
}

/// Середину фразы заглушили точками громкости: музыка возвращается только там.
#[test]
fn only_the_audible_part_of_a_phrase_ducks_music() {
    let mut studio = Studio::new();
    let clip = studio.voice_clip();
    let content = studio
        .project
        .media_source(studio.voice)
        .unwrap()
        .content_key();
    let mut spoken = [-24.0; 12];
    spoken[0] = -70.0;
    spoken[11] = -70.0;
    studio.hearing = Hearing::default();
    studio.hearing.learn(content, &profile(&spoken));
    studio.set(
        studio.voice_track,
        TrackState::Role(RoleChoice::Chosen(SoundRole::Voice)),
    );
    for (at, volume) in [(3.0, 100.0), (3.1, 0.0), (8.9, 0.0), (9.0, 100.0)] {
        let volume_of = StyleParameter::Volume.into();
        studio
            .project
            .set_clip_keyframe(clip, volume_of, seconds(at), volume)
            .unwrap();
    }
    assert_eq!(studio.ducked_at([2.0, 6.0, 10.0]), [-12, 0, -12]);
}
