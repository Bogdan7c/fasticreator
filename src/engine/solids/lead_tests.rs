//! Кто едет за падающим предметом: копии вокруг него и частицы, которые с него летят. От документа до кадра.
#![allow(clippy::unwrap_used)]
use super::{
    hit_tests::{steps, timeline},
    picture_tests::{is_lit, rope},
    tests::{Stage, choice, range, seconds},
};
use crate::model::{
    copies::{Copies, CopiesKnob},
    ids::ClipId,
    physics::{PhysicsKnob as Knob, PhysicsRole},
    project::ClipSpec,
    simulation::{ParticleKnob, ParticlePreset},
    time::Time,
};
use crate::test_support::DirectEdits;
use media_engine::{test_support::Pixels, timeline::DustOrigin};
use property::{Id, KnobValue};

/// Почти неподвижные искорки: где родились, там и видно.
fn embers(stage: &mut Stage, values: &[(ParticleKnob, KnobValue)]) -> ClipId {
    let frame = stage.project.settings().frame_size();
    let preset = ParticlePreset::find(Id::new("sparks").unwrap()).unwrap();
    let spec = ClipSpec::simulation("Embers", preset.simulation(frame), range(0.0, 6.0));
    let clip = stage.put(spec, [0.0; 2]);
    let calm = [
        (ParticleKnob::Speed, 0.0),
        (ParticleKnob::Gravity, 0.0),
        (ParticleKnob::Wind, 0.0),
        (ParticleKnob::Flutter, 0.0),
        (ParticleKnob::Depth, 0.0),
        (ParticleKnob::Life, 3.0),
        (ParticleKnob::OwnSize, 24.0),
    ];
    let calm = calm.map(|(knob, value)| (knob, KnobValue::from(value)));
    let values = calm.iter().chain(values);
    let values: Vec<_> = values
        .map(|(knob, value)| (knob.id(), value.clone()))
        .collect();
    let project = &mut stage.project;
    project
        .set_simulation_values(clip, &values.into_iter().collect())
        .unwrap();
    clip
}

/// Светится ли хоть что-нибудь на отрезке от одной точки кадра до другой.
fn is_lit_between(pixels: &Pixels, from: [f64; 2], to: [f64; 2]) -> bool {
    (0..=60).any(|step| {
        let part = f64::from(step) / 60.0;
        is_lit(
            pixels,
            [0, 1].map(|side| from[side] + (to[side] - from[side]) * part),
        )
    })
}

/// Копии, расставленные вокруг ящика, падают вместе с ним.
#[test]
fn copies_around_a_box_fall_with_it() {
    let mut stage = Stage::new();
    let crate_ = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let dots = stage.square(PhysicsRole::Obstacle, [500.0, 0.0]);
    let project = &mut stage.project;
    project.set_clip_physics(dots, None).unwrap();
    project
        .set_clip_copies(dots, Some(Copies::default()))
        .unwrap();
    let values = [(CopiesKnob::Arrange.id(), choice("path"))];
    project.set_copies_values(dots, &values.into()).unwrap();
    project.set_copies_guide(dots, crate_).unwrap();
    // Копии выступают за край ящика на половину своей стороны.
    let beside = |pixels: &Pixels, middle: f64| {
        is_lit_between(pixels, [-70.0, middle - 45.0], [-70.0, middle + 45.0])
    };
    let before = stage.shoot(0.0);
    assert!(beside(&before, -300.0) && !beside(&before, 490.0));
    let after = stage.shoot(4.0);
    assert!(beside(&after, 490.0) && !beside(&after, -300.0));
}

/// Источник, привязанный к ящику, летит вместе с ним и оставляет след там, где пролетел.
#[test]
fn a_falling_source_leaves_its_trail_on_the_way() {
    for leaves_trail in [true, false] {
        let mut stage = Stage::new();
        let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
        let trail = [(ParticleKnob::Trail, KnobValue::Flag(leaves_trail))];
        let embers = embers(&mut stage, &trail);
        stage.restyle(embers, |style| (style.pos_x, style.pos_y) = (200.0, -300.0));
        let project = &mut stage.project;
        project
            .set_clip_parent(embers, Some(load), seconds(0.0))
            .unwrap();
        // За секунду ящик пролетает почти весь кадр.
        let place = f64::from(stage.look(load, 1.0).0.y);
        assert!(place > 0.0, "{place}");
        let pixels = stage.shoot(1.0);
        // Самая свежая искорка ещё мала, поэтому смотрим чуть выше.
        let source = is_lit_between(&pixels, [200.0, place - 40.0], [200.0, place]);
        assert!(source, "источник уже внизу");
        let above = is_lit_between(&pixels, [200.0, -280.0], [200.0, -120.0]);
        assert_eq!(above, leaves_trail, "след");
    }
}

/// С края ящика и с верёвки частицы летят там, где те сейчас, а сам край процессор помнит таким, каким его нарисовали.
#[test]
fn particles_leave_the_edge_of_what_has_fallen() {
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    let edge = [(ParticleKnob::Origin, choice("edge"))];
    let embers = embers(&mut stage, &edge);
    stage.project.set_particle_source(embers, load).unwrap();
    let pixels = stage.shoot(4.0);
    assert!(is_lit_between(&pixels, [-56.0, 450.0], [-56.0, 530.0]));
    assert!(!is_lit_between(&pixels, [-56.0, -350.0], [-56.0, -250.0]));

    let cord = rope(&mut stage, [300.0, -200.0], [600.0, -200.0]);
    stage.set(cord, Knob::FinishHeld, KnobValue::Flag(false));
    stage.project.set_particle_source(embers, cord).unwrap();
    let last = steps(&timeline(&stage.plan()), embers, 120).pop().unwrap();
    assert!(matches!(last.origin, DustOrigin::Edge(_)), "с верёвки");
    assert!(last.lead.unwrap().line.is_some(), "ход пишет видеокарта");
    let pixels = stage.shoot(5.0);
    // Верёвка висит под гвоздём, а частицы шире её самой.
    assert!(is_lit_between(&pixels, [270.0, 0.0], [294.0, 0.0]));
    assert!(!is_lit_between(&pixels, [400.0, -200.0], [600.0, -200.0]));
}

/// Историю шагов помнят и там, где тело ещё не отпустили: до того его никто не везёт.
#[test]
fn nobody_is_carried_before_the_fall() {
    let mut stage = Stage::new();
    let load = stage.square(PhysicsRole::Solid, [0.0, -300.0]);
    stage.set(load, Knob::Starts, choice("at_time"));
    stage.set(load, Knob::StartTime, 1.0.into());
    let trail = [(ParticleKnob::Trail, KnobValue::Flag(true))];
    let embers = embers(&mut stage, &trail);
    let project = &mut stage.project;
    project
        .set_clip_parent(embers, Some(load), Time::ZERO)
        .unwrap();
    let steps = steps(&timeline(&stage.plan()), embers, 400);
    let first = steps.iter().position(|step| step.ride.is_some());
    // Расчёт начинается раньше клипа, но не позже него.
    let first = first.expect("после отпускания источник везут");
    assert!(first >= 60, "{first}");
    assert!(steps[first..].iter().all(|step| step.ride.is_some()));
}
