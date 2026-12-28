//! Силы монтажа и частицы: ветер, который качает флаг, несёт и искры рядом с ним.
use super::{
    particles::{assert_same, difference, knob, pour, sharp, shoot},
    *,
};
use crate::model::knowledge::Knowledge;
use crate::model::{
    ids::ClipId,
    physics::{ForceKind, PhysicsKnob},
    simulation::ParticleKnob,
};
use crate::test_support::DirectEdits;
use media_engine::test_support::Pixels;

fn blow(montage: &mut Montage, kind: ForceKind, at: TimeRange) -> ClipId {
    let track = montage.project.add_track(TrackKind::Text, "Force");
    let spec = ClipSpec::force(kind, at);
    montage.project.add_clip(track, spec).unwrap()
}

fn tune(montage: &mut Montage, force: ClipId, knob: PhysicsKnob, value: f32) {
    let values = [(knob.id(), value.into())];
    let project = &mut montage.project;
    project.set_physics_values(force, &values.into()).unwrap();
}

/// Середина всего, что светится, от середины кадра, в долях его сторон.
fn middle(pixels: &Pixels) -> [f64; 2] {
    let [width, height] = [FRAME.width, FRAME.height].map(|side| side as usize);
    let (mut sum, mut whole) = ([0.0; 2], 0.0);
    for (number, dot) in pixels.tight().chunks(4).enumerate() {
        let light = f64::from(dot[0]);
        whole += light;
        sum[0] += light * ((number % width) as f64 / width as f64 - 0.5);
        sum[1] += light * ((number / width) as f64 / height as f64 - 0.5);
    }
    sum.map(|side| side / whole)
}

const FRAME: PixelSize = PixelSize {
    width: 640,
    height: 360,
};

#[test]
fn wind_and_gravity_of_the_timeline_move_particles() {
    let mut montage = sharp();
    let sparks = pour(&mut montage, "sparks", range(0.0, 4.0));
    let calm = shoot(&montage, 2.0);
    let wind = blow(&mut montage, ForceKind::Wind, range(0.0, 4.0));
    let blown = shoot(&montage, 2.0);
    assert!(middle(&blown)[0] > middle(&calm)[0] + 0.1);
    tune(&mut montage, wind, PhysicsKnob::Direction, 180.0);
    assert!(middle(&shoot(&montage, 2.0))[0] < middle(&calm)[0] - 0.1);

    // Кому силы не нужны, тот их не чувствует.
    knob(&mut montage, sparks, ParticleKnob::Feels, 0.0.into());
    assert_same(&shoot(&montage, 2.0), &calm, "Feels forces: 0");
    knob(&mut montage, sparks, ParticleKnob::Feels, 100.0.into());
    tune(&mut montage, wind, PhysicsKnob::Strength, 0.0);
    assert_same(&shoot(&montage, 2.0), &calm, "ветер стих");

    let gravity = blow(&mut montage, ForceKind::Gravity, range(0.0, 4.0));
    assert_same(&shoot(&montage, 2.0), &calm, "обычная тяжесть");
    tune(&mut montage, gravity, PhysicsKnob::Direction, -90.0);
    assert!(middle(&shoot(&montage, 2.0))[1] < middle(&calm)[1] - 0.1);
}

/// Облако повернули, а ветер дует туда же.
#[test]
fn a_turned_cloud_is_blown_the_same_way() {
    let mut montage = sharp();
    let dust = pour(&mut montage, "dust", range(0.0, 4.0));
    let project = &mut montage.project;
    let style = project.clip(dust).unwrap().style().clone();
    let mut turned = style;
    turned.rotation = 180.0;
    project
        .set_clip_style(dust, turned, &Knowledge::default())
        .unwrap();
    knob(
        &mut montage,
        dust,
        ParticleKnob::Wraps,
        property::KnobValue::Flag(false),
    );
    let calm = shoot(&montage, 2.0);
    let pull = blow(&mut montage, ForceKind::Wind, range(0.0, 4.0));
    tune(&mut montage, pull, PhysicsKnob::Strength, 60.0);
    assert!(middle(&shoot(&montage, 2.0))[0] > middle(&calm)[0] + 0.05);
}

/// Ветер встречает снег уже первым кадром, а разрез не меняет ни одного.
#[test]
fn wind_blows_before_the_first_frame_and_cuts_do_not_show() {
    let mut montage = sharp();
    let snow = pour(&mut montage, "snow", range(1.0, 8.0));
    let calm = shoot(&montage, 1.0);
    let wind = blow(&mut montage, ForceKind::Wind, range(1.0, 8.0));
    tune(&mut montage, wind, PhysicsKnob::Strength, 40.0);
    assert!(difference(&shoot(&montage, 1.0), &calm) > 1.0);
    let whole = shoot(&montage, 6.0);
    montage.project.split_clip(snow, seconds(4.0)).unwrap();
    assert_same(&shoot(&montage, 6.0), &whole, "разрезали снег");
    montage.project.split_clip(wind, seconds(3.0)).unwrap();
    assert_same(&shoot(&montage, 6.0), &whole, "разрезали ветер");
}

/// Клип силы не рисуется, но его правку плеер обязан заметить.
#[test]
fn an_edited_wind_is_news_for_the_player() {
    let mut montage = sharp();
    pour(&mut montage, "snow", range(0.0, 4.0));
    let wind = blow(&mut montage, ForceKind::Wind, range(0.0, 4.0));
    let plan = |montage: &Montage| PlaybackPlan::snapshot(&montage.project).unwrap();
    let before = plan(&montage);
    assert!(before.has_same_playback_as(&plan(&montage)));
    tune(&mut montage, wind, PhysicsKnob::Strength, 10.0);
    assert!(!before.has_same_playback_as(&plan(&montage)));
}
