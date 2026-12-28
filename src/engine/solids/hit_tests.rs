//! Что бывает после удара: искры, звук и ключи вместо расчёта.
use super::{Stock, tests::*};
use crate::model::knowledge::Knowledge;
use crate::test_support::DirectEdits;
use crate::{
    engine::{
        automation::SoundAutomation,
        plan::PlaybackPlan,
        timeline::{TimelineBuilder, build_timeline},
        to_media_time,
    },
    model::{
        ids::{ClipId, MediaId},
        media::{MediaSourceSpec, MediaStreams},
        physics::{PhysicsKnob, PhysicsRole},
        project::ClipSpec,
        simulation::ParticlePreset,
        time::Time,
    },
};
use media_engine::timeline::{AudioClip, DustStep, Moment, Timeline, VisualContent};
use property::Id;
use std::sync::Arc;

fn hit_sound(stage: &mut Stage) -> MediaId {
    let streams = MediaStreams {
        video: false,
        audio: true,
    };
    let spec = MediaSourceSpec::new("hit.wav", streams, seconds(0.5)).with_path("/media/hit.wav");
    stage.project.add_source(spec).unwrap()
}

pub(super) fn timeline(plan: &PlaybackPlan) -> Timeline {
    let Stock {
        offline,
        shelves,
        permits,
        ..
    } = stock();
    build_timeline(
        plan,
        &offline,
        &SoundAutomation::default(),
        &shelves,
        &permits,
    )
}

fn sparks(stage: &mut Stage, of: ClipId) -> ClipId {
    let preset = ParticlePreset::find(Id::new("sparks").unwrap()).unwrap();
    let frame = stage.project.settings().frame_size();
    let own = preset.at_hits_of(of, frame);
    stage.put(
        ClipSpec::simulation("Sparks", own, range(0.0, 6.0)),
        [0.0; 2],
    )
}

/// Записи шагов частиц за первые `count` шестидесятых.
pub(super) fn steps(timeline: &Timeline, clip: ClipId, count: u32) -> Vec<DustStep> {
    let clips = timeline.visual_tracks.iter().flat_map(|track| &track.clips);
    let own = clips.clone().find(|own| own.id == clip.value()).unwrap();
    let VisualContent::Dust(dust) = &own.content else {
        panic!("не частицы");
    };
    let at = Moment::from(to_media_time(Time::ZERO));
    (0..count).map(|number| dust.step_at(number, at)).collect()
}

/// Ящик ударяется о пол один раз, и искры вылетают один раз, там и тогда, где он ударился.
#[test]
fn a_hit_throws_sparks_once_and_in_its_place() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [300.0, -300.0]);
    let sparks = sparks(&mut stage, clip);
    let plan = stage.plan();
    let steps = steps(&timeline(&plan), sparks, 300);
    let born: Vec<usize> = steps
        .iter()
        .enumerate()
        .filter(|(_, step)| step.burst > 0)
        .map(|(number, _)| number)
        .collect();
    assert_eq!(born.len(), 1, "{born:?}");
    // 740 точек пути при тысяче точек в секунду за секунду.
    let fell = (2.0 * 740.0 / 1000.0_f64).sqrt() * 60.0;
    assert!(
        (born[0] as f64 - fell).abs() < 3.0,
        "{born:?} вместо {fell}"
    );
    assert!(steps.iter().all(|step| step.rate == 0.0));
    let strikes = found(&plan, clip).strikes_of(&[clip], range(0.0, 6.0));
    assert_eq!(strikes.len(), 1);
    near(strikes[0].place.y, 540.0, 3.0);
    near(strikes[0].place.x, 300.0, 55.0);
}

fn knocks(timeline: &Timeline) -> &[AudioClip] {
    &timeline.audio_clips
}

/// Звук слышен в миг удара; высокое падение громче низкого, а слабые удары можно не слышать.
#[test]
fn a_hit_is_heard_when_it_happens() {
    let mut stage = Stage::new();
    let high = stage.square(PhysicsRole::Solid, [-300.0, -500.0]);
    let low = stage.square(PhysicsRole::Solid, [300.0, 200.0]);
    let sound = hit_sound(&mut stage);
    for clip in [high, low] {
        stage.project.set_hit_sound(clip, Some(sound)).unwrap();
    }
    let heard = |stage: &Stage| {
        let timeline = timeline(&stage.plan());
        let mut heard: Vec<(f64, f32)> = knocks(&timeline)
            .iter()
            .map(|knock| {
                let start = knock.range.start;
                (start.as_secs_f64(), knock.style.gain_at(start))
            })
            .collect();
        heard.sort_by(|a, b| a.0.total_cmp(&b.0));
        heard
    };
    let both = heard(&stage);
    assert_eq!(both.len(), 2, "{both:?}");
    // Нижний пролетел 290 точек, верхний — 990.
    assert!((both[0].0 - 0.76).abs() < 0.06, "{both:?}");
    assert!((both[1].0 - 1.41).abs() < 0.06, "{both:?}");
    assert!(both[1].1 > both[0].1 * 1.5, "{both:?}");
    stage.set(low, PhysicsKnob::HitLeast, 90.0.into());
    assert_eq!(heard(&stage).len(), 1);
    // Файл держат и удары: без предупреждения его не убрать.
    assert_eq!(stage.project.clips_using_media(sound), [high, low]);
}

/// Окно не ждёт расчёта: звуки появляются, когда он закончился, и об этом можно узнать.
#[test]
fn the_window_hears_hits_when_they_are_ready() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [0.0, -500.0]);
    let sound = hit_sound(&mut stage);
    stage.project.set_hit_sound(clip, Some(sound)).unwrap();
    hits_come_when_they_are_ready(&stage, clip);
}

/// То же с инструментом, который отвечает на удары: своего звука у ящика нет.
#[test]
fn an_instrument_answers_when_the_hits_are_ready() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [0.0, -500.0]);
    let named = protocol::ObjectId::Clip(clip.value()).to_string();
    stage.project = crate::engine::music_tests::after(
        &stage.project,
        serde_json::json!([{"op": "instrument.place", "input": {"new": {
            "sound": {"name": "drum"}, "timeline": {"start": "0s", "end": "6s"},
            "plays": {"hits": {"of": [named]}}}}}]),
    );
    hits_come_when_they_are_ready(&stage, clip);
}

fn hits_come_when_they_are_ready(stage: &Stage, clip: ClipId) {
    let plan = Arc::new(stage.plan());
    let mut builder = TimelineBuilder::default();
    let Stock {
        offline,
        shelves,
        permits,
        ..
    } = stock();
    let automation = Arc::default();
    let build = |builder: &mut TimelineBuilder| {
        let timeline = builder.build(&plan, &offline, &automation, &shelves, &permits);
        timeline.audio_clips.len()
    };
    build(&mut builder);
    let bodies = plan.bodies().unwrap();
    super::tests::look_in(&plan, clip, 5.99);
    while bodies.unhurried().readiness().unwrap().ready < seconds(6.0) {
        std::thread::yield_now();
    }
    assert!(builder.is_outdated(&shelves), "удары досчитались");
    assert_eq!(build(&mut builder), 1);
    assert!(!builder.is_outdated(&shelves));
}

/// Падение ложится на несколько ключей, повторяет расчёт и возвращается обратно.
#[test]
fn a_fall_becomes_a_few_keys_and_comes_back() {
    let mut stage = Stage::new();
    let clip = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    stage.restyle(clip, |style| style.rotation = 20.0);
    stage.set(clip, PhysicsKnob::Bounce, 60.0.into());
    let before = stage.project.clip(clip).unwrap().clone();
    let moments: Vec<f64> = (0..58).map(|number| f64::from(number) / 10.0).collect();
    let fall =
        |stage: &Stage| -> Vec<_> { moments.iter().map(|at| stage.look(clip, *at)).collect() };
    let counted = fall(&stage);

    let plan = stage.plan();
    let bodies = plan.bodies().unwrap();
    super::tests::look_in(&plan, clip, 5.99);
    while bodies.unhurried().readiness().unwrap().ready < seconds(6.0) {
        std::thread::yield_now();
    }
    let knowledge = Knowledge::default();
    let knowledge = knowledge.with_bodies(&stage.project, Some(bodies.unhurried()));
    let frame = stage.project.settings().frame_rate().frame_duration();
    let sights = stage.project.sights_of(clip, &knowledge);
    let own = stage.project.clip(clip).unwrap();
    let (from, takes) = own.fall_takes(&sights, frame).unwrap();
    let project = &mut stage.project;
    project.turn_fall_into_keys(clip, from, &takes).unwrap();

    let own = stage.project.clip(clip).unwrap();
    assert_eq!(own.released_at(), None);
    let keys = own.keyframes().path().track().keys().len();
    assert!((3..40).contains(&keys), "ключей {keys}");
    assert!(stage.plan().bodies().is_none(), "считать больше нечего");
    for (at, ((place, turn), (own, own_turn))) in
        moments.iter().zip(counted.iter().zip(fall(&stage)))
    {
        let away = place.minus(own).length();
        assert!(away < 6.0, "{at}: {place:?} и {own:?}");
        assert!((turn - own_turn).abs() < 2.0, "{at}: {turn} и {own_turn}");
    }

    stage.project.bring_fall_back(clip).unwrap();
    assert_eq!(*stage.project.clip(clip).unwrap(), before);
    assert_eq!(fall(&stage), counted);
}
