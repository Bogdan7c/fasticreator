use super::*;
use crate::model::{
    clip_style::StyleEdit,
    ear::{Hears, SoundSpectrum},
    ids::CompoundId,
    keyframe::StyleParameter,
    media::{MediaSourceSpec, MediaStreams},
    motion::{Cycle, CycleKind, Motion, MotionKind, Subject},
    project::{ClipSpec, LinkPolicy, MotionEdit, Speed, TrackId, TrackState},
    time::TimeRange,
};

/// Песня: удар баса в начале каждой секунды, между ними тихо.
#[derive(Debug)]
struct Drum;

impl SoundSpectrum for Drum {
    fn steps_per_second(&self) -> u32 {
        100
    }

    fn power_between(&self, low: f32, _high: f32) -> Vec<f32> {
        let beat = if low < 100.0 { 0.5 } else { 0.0 };
        let steps = (0..6_000).map(|step| if step % 100 < 8 { beat } else { 0.0 });
        steps.collect()
    }
}

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(from: f64, to: f64) -> TimeRange {
    TimeRange::new(seconds(from), seconds(to)).unwrap()
}

/// Титр с четвёртой секунды по десятую и песня с нулевой.
struct Scene {
    project: Project,
    knowledge: Knowledge,
    title: ClipId,
    song: ClipId,
    music: TrackId,
}

fn scene() -> Scene {
    let mut project = Project::new(Default::default());
    let source = MediaSourceSpec::new("song", MediaStreams::only(MediaKind::Audio), seconds(60.0));
    let source = project.add_source(source).unwrap();
    let texts = project.add_track(TrackKind::Text, "T1");
    let music = project.add_track(TrackKind::Audio, "A1");
    let spec = ClipSpec::text("Boom", "Boom", range(4.0, 10.0));
    let title = project.add_clip(texts, spec).unwrap();
    let song = ClipSpec::media_stream(
        "song",
        source,
        MediaKind::Audio,
        range(0.0, 30.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    let song = project.add_clip(music, song).unwrap();
    let mut scene = Scene {
        project,
        knowledge: Knowledge::default(),
        title,
        song,
        music,
    };
    scene.listen_to(EarSource::Track(music), (20.0, 150.0));
    scene
}

impl Scene {
    fn listen_to(&mut self, from: EarSource, pitch: (f32, f32)) {
        let pulse = Cycle::new(CycleKind::Pulse, Subject::Letters).heard_by(Ear::new(from, pitch));
        let edit = MotionEdit::Replace(vec![MotionKind::Cycle(pulse)]);
        self.project
            .edit_clip_motion(self.title, edit, &Knowledge::default())
            .unwrap();
        self.project.tie_together(&self.knowledge);
    }

    fn hear_song(&mut self) {
        let wanted = self.project.unheard_sounds(&self.knowledge);
        assert_eq!(wanted.len(), 1);
        self.hear(wanted[0], Some(Arc::new(Drum)));
    }

    fn hear(&mut self, file: MediaContentKey, sound: Option<Arc<dyn SoundSpectrum>>) {
        let heard = self.knowledge.heard().with(file, sound);
        self.knowledge = self.knowledge.with_heard(heard);
        self.project.tie_together(&self.knowledge);
    }

    fn fold(&mut self, clip: ClipId) -> CompoundId {
        let folded =
            self.project
                .fold_into_compound(&[clip], LinkPolicy::IgnoreLinks, &self.knowledge);
        self.project.tie_together(&self.knowledge);
        folded.unwrap().compound
    }

    /// Насколько титр вырос в момент монтажа `at`.
    fn growth(&self, at: f64) -> f32 {
        let clip = self.project.clip(self.title).unwrap();
        growth_of(clip, seconds(at))
    }
}

fn growth_of(clip: &Clip, at: Time) -> f32 {
    let poses = clip
        .motions()
        .poses_at(clip.local_time(at), clip.duration(), clip.crowd(), |_| 1);
    poses[0].poses[0].scale - 100.0
}

#[test]
fn a_title_jumps_on_the_beat_and_settles() {
    let mut scene = scene();
    assert_eq!(
        scene.growth(5.02),
        0.0,
        "пока файл не прослушан, титр стоит"
    );
    scene.hear_song();
    assert_eq!(scene.project.unheard_sounds(&scene.knowledge), []);
    let on_beat = scene.growth(5.0);
    assert!((on_beat - 15.0).abs() < 0.5, "{on_beat}");
    assert!(scene.growth(5.2) < on_beat * 0.6);
    assert_eq!(scene.growth(5.9), 0.0);
    assert_eq!(scene.growth(4.99), 0.0, "раньше удара он не дёргается");
}

#[test]
fn only_the_asked_pitch_counts() {
    let mut scene = scene();
    scene.hear_song();
    scene.listen_to(EarSource::Track(scene.music), (2_500.0, 20_000.0));
    assert_eq!(scene.growth(5.02), 0.0);
}

/// Песню сдвинули, порезали, ускорили: движение идёт под то, что звучит теперь.
#[test]
fn the_motion_follows_the_music_as_it_is_now() {
    let mut scene = scene();
    scene.hear_song();
    let (project, song) = (&mut scene.project, scene.song);
    project.split_clip(song, seconds(6.0)).unwrap();
    project.tie_together(&scene.knowledge);
    assert!(scene.growth(7.02) > 10.0, "разрез музыки не слышен");

    let right = scene.project.track(scene.music).unwrap().clips()[1].id();
    scene
        .project
        .move_clip(right, scene.music, seconds(6.5))
        .unwrap();
    scene.project.tie_together(&scene.knowledge);
    assert_eq!(scene.growth(8.02), 0.0);
    assert!(scene.growth(8.52) > 10.0, "удары переехали вместе с песней");

    scene
        .project
        .delete_clip(right, &Knowledge::default())
        .unwrap();
    scene.project.tie_together(&scene.knowledge);
    assert_eq!(scene.growth(8.52), 0.0, "нет музыки — нет движения");
    assert!(scene.growth(5.02) > 10.0);
}

#[test]
fn volume_and_mute_do_not_change_the_motion() {
    let mut scene = scene();
    scene.hear_song();
    let loud = scene.growth(5.02);
    let quiet = [StyleEdit::Number(StyleParameter::Volume, 20.0)];
    scene
        .project
        .edit_clip_style(scene.song, &quiet, &scene.knowledge)
        .unwrap();
    scene
        .project
        .set_track_state(scene.music, TrackState::Muted(true))
        .unwrap();
    scene.project.tie_together(&scene.knowledge);
    assert!((scene.growth(5.02) - loud).abs() < 1e-3);
}

/// Титр свернули в составной клип, а музыка осталась снаружи: он всё ещё под неё прыгает.
#[test]
fn a_folded_title_still_hears_the_music_outside() {
    let mut scene = scene();
    scene.hear_song();
    let before = scene.growth(5.02);
    let folded = scene.fold(scene.title);
    let inside = SequenceId::Compound(folded);
    let clip = scene.project.clip_in(inside, scene.title).unwrap();
    assert_eq!(clip.start(), Time::ZERO);
    assert!((growth_of(clip, seconds(1.02)) - before).abs() < 0.5);
}

/// Свернули одну музыку: снаружи она звучит тем же, и движение её находит.
#[test]
fn music_inside_a_compound_is_heard_outside() {
    let mut scene = scene();
    scene.hear_song();
    scene.fold(scene.song);
    // Дорожка песни уехала внутрь или опустела: слышно всё, что звучит.
    scene.listen_to(EarSource::Everything, (20.0, 150.0));
    assert!(scene.growth(5.02) > 10.0);
}

#[test]
fn a_lost_track_falls_back_to_everything() {
    let mut scene = scene();
    scene.hear_song();
    scene.listen_to(EarSource::Track(TrackId::from_value(900)), (20.0, 150.0));
    assert!(scene.growth(5.02) > 10.0);
}

#[test]
fn an_unreadable_file_is_not_asked_again() {
    let mut scene = scene();
    let wanted = scene.project.unheard_sounds(&scene.knowledge);
    scene.hear(wanted[0], None);
    assert_eq!(scene.project.unheard_sounds(&scene.knowledge), []);
    assert_eq!(scene.growth(5.02), 0.0);
}

/// Услышанное — не правка: сохранять из-за него нечего, а показ обязан обновиться.
#[test]
fn hearing_is_not_an_edit() {
    let mut scene = scene();
    let before = scene.project.clone();
    scene.hear_song();
    assert_eq!(scene.project, before);
    let ear = |project: &Project| {
        let motion: Motion = project.clip(scene.title).unwrap().motions().as_slice()[0].clone();
        motion.kind().ear().unwrap().clone()
    };
    assert!(!ear(&scene.project).hears_like(&ear(&before)));
    assert_eq!(ear(&before).hears, Hears::Beats);
}

/// Волна по копиям спрашивает громкость сразу для многих моментов. Ответ тот же, что по одному, а каждая
/// секунда песни читается один раз, сколько бы кадров её ни спросили.
#[test]
fn many_moments_are_heard_as_one_by_one() {
    let mut scene = scene();
    scene.hear_song();
    let clip = scene.project.clip(scene.title).unwrap();
    let motion = &clip.motions().as_slice()[0];
    let ear = motion.kind().ear().unwrap();
    // Начало раньше самой песни: там тихо.
    let moments: Vec<Time> = (0..400)
        .map(|step| seconds(f64::from(step) * 0.0137))
        .collect();
    let together = ear.levels_along(moments.iter().copied());
    for (moment, level) in moments.iter().zip(&together) {
        let alone = ear.level_at(*moment, 0);
        assert!(
            (alone - level).abs() < 0.02,
            "{moment:?}: {level} вместо {alone}"
        );
    }
    assert!(together.iter().any(|level| *level > 0.9), "удары слышны");
    let known = || {
        let seconds = ear.tied().unwrap().montage.known.0.get().unwrap();
        seconds
            .iter()
            .filter(|second| second.get().is_some())
            .count()
    };
    // Титр стоит на 4–10 секундах, моменты кончаются на десятой.
    let read = known();
    assert!((6..=8).contains(&read), "{read}");
    ear.levels_along(moments.iter().copied());
    assert_eq!(known(), read);
}

/// Во что обходится одна волна под звук: столько раз за кадр её спрашивает смаз.
#[test]
#[ignore = "замер, а не проверка"]
fn a_wave_under_sound_costs() {
    let mut scene = scene();
    scene.hear_song();
    let clip = scene.project.clip(scene.title).unwrap();
    let mut kind = clip.motions().as_slice()[0].kind().clone();
    kind.go_by_copies(crate::model::motion::CopiesMove::InTurn);
    let motions =
        crate::model::motion::ClipMotions::new(vec![Motion::new(MotionId::from_value(1), kind)]);
    let actor = crate::model::motion::Actor::new(
        Subject::Drawing,
        crate::model::settings::FrameSize::new(1920, 1080).unwrap(),
    );
    let started = std::time::Instant::now();
    for step in 0..1_000 {
        let at = seconds(f64::from(step) * 0.005);
        std::hint::black_box(motions.turns_at((at, seconds(6.0)), actor, 200, |_| true));
    }
    eprintln!("одна волна: {:?}", started.elapsed() / 1_000);
}
