#![allow(clippy::unwrap_used)]
use super::*;

fn shown(physics: &Physics) -> Vec<&'static str> {
    let knobs = physics.shown_knobs(Time::ZERO).into_iter();
    knobs.map(|knob| knob.id().as_str()).collect()
}

/// Порядок имён в коде и в описании один: иначе ручка читала бы чужое значение.
#[test]
fn every_knob_reads_its_own_description() {
    for (knob, name) in [
        (PhysicsKnob::Acts, "acts"),
        (PhysicsKnob::Reach, "reach"),
        (PhysicsKnob::Weight, "weight"),
        (PhysicsKnob::KeepsPush, "keeps_push"),
        (PhysicsKnob::Throw, "throw"),
        (PhysicsKnob::Meets, "meets"),
    ] {
        assert_eq!(knob.id().as_str(), name);
    }
    assert_eq!(PhysicsKnob::all().len(), PhysicsKnob::HitLeast as usize + 1);
    let label = PhysicsKnob::label(PhysicsKnob::Bounce.id());
    assert_eq!(label.as_deref(), Some("Physics: Bounce"));
}

/// У каждой роли видны только её ручки, и у новичка их немного.
#[test]
fn every_role_shows_its_own_knobs() {
    let solid = Physics::new(PhysicsRole::Solid);
    let knobs = shown(&solid);
    assert!(knobs.contains(&"weight") && knobs.contains(&"starts"));
    assert!(!knobs.contains(&"reach") && !knobs.contains(&"start_time"));
    let obstacle = Physics::new(PhysicsRole::Obstacle);
    assert_eq!(shown(&obstacle), ["acts", "bounce", "grip", "meets"]);
    for force in ForceKind::ALL {
        let physics = Physics::new(PhysicsRole::Force(force));
        assert_eq!(physics.force(), Some(force));
        let knobs = shown(&physics);
        assert_eq!(
            knobs.contains(&"reach"),
            !force.is_everywhere(),
            "{force:?}"
        );
        assert_eq!(knobs.contains(&"direction"), force.is_everywhere());
        assert!(!knobs.contains(&"weight"));
    }
}

#[test]
fn chosen_words_are_understood() {
    let mut physics = Physics::new(PhysicsRole::Solid);
    assert_eq!(physics.pieces(), Pieces::Letters);
    assert_eq!(physics.start(), Start::AfterIn);
    assert_eq!(physics.edges(), HoldingEdges::Bottom);
    for (knob, name) in [
        (PhysicsKnob::Pieces, "words"),
        (PhysicsKnob::Starts, "at_time"),
        (PhysicsKnob::Edges, "all"),
        (PhysicsKnob::Meets, "except"),
    ] {
        physics.set_constant(knob.id(), &choice(name));
    }
    assert_eq!(physics.pieces(), Pieces::Words);
    assert_eq!(
        physics.start(),
        Start::At(Time::try_from_secs_f64(1.0).unwrap())
    );
    assert_eq!(physics.edges(), HoldingEdges::All);
    assert_eq!(physics.meeting_rule(), MeetingRule::Except);
}

#[test]
fn a_ride_carries_points_like_a_rigid_body() {
    let ride = Ride {
        start: MaskVector::new(10.0, 0.0),
        place: MaskVector::new(100.0, 50.0),
        turn: 90.0,
    };
    let near = |point: MaskVector, x: f32, y: f32| {
        assert!(
            (point.x - x).abs() < 1e-3 && (point.y - y).abs() < 1e-3,
            "{point:?}"
        );
    };
    near(ride.carried(ride.start), 100.0, 50.0);
    // Точка справа от середины после поворота по часовой стрелке оказалась снизу.
    near(ride.carried(MaskVector::new(20.0, 0.0)), 100.0, 60.0);
}

/// У каждой роли видно только то, что на неё действует: лишняя ручка обещала бы то, чего не будет.
#[test]
fn ties_and_cloth_show_their_own_knobs() {
    let knobs = |role| shown(&Physics::new(role));
    let rope = knobs(PhysicsRole::Link(LinkKind::Rope));
    assert!(rope.contains(&"strands") && rope.contains(&"stiffness") && rope.contains(&"breaks"));
    // Порог появляется, только когда верёвке разрешили рваться.
    assert!(!rope.contains(&"breaks_at"));
    assert!(!rope.contains(&"coils") && !rope.contains(&"speed"));
    let spring = knobs(PhysicsRole::Link(LinkKind::Spring));
    assert!(spring.contains(&"coils") && spring.contains(&"pace"));
    assert!(!spring.contains(&"strands") && !spring.contains(&"shading"));
    let [hinge, motor] =
        [JointKind::Hinge, JointKind::Motor].map(|kind| knobs(PhysicsRole::Joint(kind)));
    assert!(motor.contains(&"speed") && !hinge.contains(&"speed"));
    let cloth = knobs(PhysicsRole::Cloth);
    assert!(cloth.contains(&"held_by") && cloth.contains(&"shading"));
    assert!(!cloth.contains(&"puff") && !cloth.contains(&"bounce"));
    let soft = knobs(PhysicsRole::Soft);
    assert!(soft.contains(&"puff") && soft.contains(&"firmness"));
    assert!(!soft.contains(&"held_by") && !soft.contains(&"shading"));

    let mut weak = Physics::new(PhysicsRole::Link(LinkKind::Rope));
    weak.set_constant(PhysicsKnob::Breaks.id(), &KnobValue::Flag(true));
    assert!(shown(&weak).contains(&"breaks_at"));
}

/// У бьющегося сначала то, чем оно отличается, потом общее; тонкости осколков лежат в своей группе.
#[test]
fn a_brittle_object_shows_first_what_makes_it_brittle() {
    let brittle = Physics::new(PhysicsRole::Brittle);
    let knobs = brittle.shown_knobs(Time::ZERO).into_iter();
    let front = knobs.filter(|knob| knob.group().is_none());
    let front: Vec<_> = front.map(|knob| knob.id().as_str()).collect();
    assert_eq!(
        front[..5],
        ["acts", "looks_like", "toughness", "shards", "breaks_off"]
    );
    assert!(front.contains(&"stays") && !front.contains(&"burst") && !front.contains(&"variant"));
    assert!(!shown(&brittle).contains(&"pieces"));
    assert_eq!(brittle.looks_like(), LooksLike::Glass);
    let all = shown(&Physics::new(PhysicsRole::Solid));
    assert!(!all.contains(&"shards") && !all.contains(&"stays"));
}

/// Каждый вид вещества начинает со своих значений, а тронутую ручку смена вида не сбивает.
#[test]
fn each_kind_starts_with_its_own_values() {
    let number = |physics: &Physics, knob: PhysicsKnob| physics.number_at(knob, Time::ZERO);
    let fire = Physics::new(PhysicsRole::Matter(MatterKind::Fire));
    assert_eq!(number(&fire, PhysicsKnob::JetWidth), 320.0);
    assert_eq!(number(&fire, PhysicsKnob::Aim), -90.0);
    assert_eq!(number(&fire, PhysicsKnob::Detail), 180.0);
    let mut own = Physics::new(PhysicsRole::Matter(MatterKind::Water));
    own.set_constant(PhysicsKnob::JetWidth.id(), &KnobValue::Number(33.0));
    own.become_matter(MatterKind::Smoke, 1.0);
    assert_eq!(number(&own, PhysicsKnob::JetWidth), 33.0);
    assert_eq!(number(&own, PhysicsKnob::Aim), -90.0);
    own.become_matter(MatterKind::Water, 1.0);
    assert_eq!(number(&own, PhysicsKnob::Aim), 90.0);
    assert_eq!(number(&own, PhysicsKnob::Detail), 96.0);
}
