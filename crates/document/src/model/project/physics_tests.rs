#![allow(clippy::unwrap_used)]
use super::super::MotionEdit;
use super::*;
use crate::model::{
    keyframe::KeyframeParameter,
    mask::{MaskOwner, MaskShape, MaskTemplate, MaskVector},
    motion::{Edge, MotionKind, MovePreset},
    physics::{PhysicsKnob, Ride},
    project::{GapPolicy, LinkPolicy, MaskEdit, TrackKind},
    shape::{Shape, ShapeKind},
    simulation::ParticlePreset,
    test_support_bodies::{StillCounted, TellsRide},
};
use property::KnobValue;
use std::sync::Arc;

fn seconds(count: f64) -> Time {
    Time::try_from_secs_f64(count).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

fn put(project: &mut Project, spec: ClipSpec) -> ClipId {
    let track = project.add_track(TrackKind::Text, "T");
    project.add_clip(track, spec).unwrap()
}

fn solid() -> Physics {
    Physics::new(PhysicsRole::Solid)
}

fn boxed(project: &mut Project) -> ClipId {
    let shape = Shape::new(ShapeKind::Rectangle);
    let spec = ClipSpec::shape(shape, range(1.0, 5.0)).with_physics(solid());
    put(project, spec)
}

fn set(project: &mut Project, clip: ClipId, knob: PhysicsKnob, value: KnobValue) {
    let values = [(knob.id(), value)];
    project.set_physics_values(clip, &values.into()).unwrap();
}

fn choice(name: &str) -> KnobValue {
    KnobValue::Choice(property::Id::new(name).unwrap())
}

/// Тело, которое за секунду уехало вниз на сто точек и повернулось на четверть.
fn fallen(project: &Project) -> Knowledge {
    let ride = Ride {
        start: MaskVector::ZERO,
        place: MaskVector::new(0.0, 100.0),
        turn: 90.0,
    };
    let bodies = TellsRide(Told::Exact(Some(ride)));
    Knowledge::default().with_bodies(project, Some(Arc::new(bodies)))
}

/// Титр едет на плашке, которая ещё падает. Место чужого клипа помнят, но расчёт тем временем уходит вперёд, и титр едет вместе с ним: взгляд у него всё тот же.
#[test]
fn a_clip_on_a_falling_one_hears_the_newest_answer() {
    let mut project = Project::new(Default::default());
    let plate = boxed(&mut project);
    let title = put(&mut project, ClipSpec::text("T", "Title", range(1.0, 5.0)));
    project
        .set_clip_parent(title, Some(plate), seconds(1.0), &Knowledge::default())
        .unwrap();
    let down = |down: f32| {
        Told::Exact(Some(Ride {
            start: MaskVector::ZERO,
            place: MaskVector::new(0.0, down),
            turn: 0.0,
        }))
    };
    let counted = Arc::new(StillCounted::new(down(100.0)));
    let bodies: Arc<dyn Bodies> = counted.clone();
    let knowledge = Knowledge::default().with_bodies(&project, Some(bodies));
    let sights = project.sights_of(title, &knowledge);
    let clip = project.clip(title).unwrap();
    let place = || clip.posed_look_at(seconds(2.0), &sights).middle.y;
    let before = place();
    counted.tell(down(250.0));
    assert!(
        (place() - before - 150.0).abs() < 1.0,
        "{before} и {}",
        place()
    );
}

/// Отпускают тело, когда оно появилось, и всегда на границе шага расчёта.
#[test]
fn a_body_is_let_go_when_it_has_appeared() {
    let mut project = Project::new(Default::default());
    let clip = boxed(&mut project);
    let released = |project: &Project| project.clip(clip).unwrap().released_at();
    assert_eq!(released(&project), Some(seconds(1.0)), "появления нет");
    let subject = project.clip(clip).unwrap().motion_subject().unwrap();
    let mut movement = MovePreset::Rise.movement(subject);
    movement.duration = seconds(0.61);
    let edge = Edge::In;
    project
        .edit_clip_motion(
            clip,
            MotionEdit::Add(MotionKind::Move { edge, movement }),
            &Knowledge::default(),
        )
        .unwrap();
    let step = 1.0 / PHYSICS_STEPS as f64;
    let moment = released(&project).unwrap().as_secs_f64();
    assert!((moment - (1.0 + 37.0 * step)).abs() < 1e-9, "{moment}");

    set(&mut project, clip, PhysicsKnob::Starts, choice("at_time"));
    set(
        &mut project,
        clip,
        PhysicsKnob::StartTime,
        KnobValue::Number(2.0),
    );
    assert_eq!(released(&project), Some(seconds(3.0)));
    let role = PhysicsRole::Obstacle.value();
    set(&mut project, clip, PhysicsKnob::Acts, role);
    assert_eq!(released(&project), None, "препятствие не падает");
}

/// После отпускания клип там, куда его увёл расчёт. Ключи места его больше не двигают, а прозрачность — двигает.
#[test]
fn physics_takes_the_clip_over_from_its_keys() {
    let mut project = Project::new(Default::default());
    let clip = boxed(&mut project);
    set(&mut project, clip, PhysicsKnob::Starts, choice("at_time"));
    let mut style = project.clip(clip).unwrap().style().clone();
    style.pos_x = 50.0;
    project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
    for (at, place) in [(0.0, 0.0), (1.0, 50.0), (2.0, 400.0)] {
        project
            .set_clip_path_point(
                clip,
                seconds(at),
                MaskVector::new(place, 0.0),
                Default::default(),
            )
            .unwrap();
    }
    let knowledge = fallen(&project);
    let look = |at: f64| {
        let own = project.clip(clip).unwrap();
        own.posed_look_at(seconds(at), &project.sights_of(clip, &knowledge))
    };
    assert!((look(1.5).middle.x - 25.0).abs() < 1.0, "ещё ведут ключи");
    // Стоял на пятидесяти справа; четверть поворота вокруг середины кадра — и он внизу.
    let fallen = look(3.0);
    assert!(fallen.middle.minus(MaskVector::new(0.0, 150.0)).length() < 0.01);
    assert_eq!(fallen.style.rotation, 90.0);
    // Без расчёта клип стоит там, где его отпустили.
    let own = project.clip(clip).unwrap();
    let still = project.sights_of(clip, &knowledge.without_bodies());
    let still = own.posed_look_at(seconds(3.0), &still);
    assert!((still.middle.x - 50.0).abs() < 0.01);
}

/// Титр падает по буквам: сам клип стоит на месте, а двигаются его части.
#[test]
fn a_title_falls_apart_and_its_clip_stays() {
    let mut project = Project::new(Default::default());
    let spec = ClipSpec::text("T", "HI", range(0.0, 4.0)).with_physics(solid());
    let clip = put(&mut project, spec);
    let knowledge = fallen(&project);
    let own = project.clip(clip).unwrap();
    assert!(own.falls_apart());
    let look = own.posed_look_at(seconds(2.0), &project.sights_of(clip, &knowledge));
    assert_eq!(look.style.rotation, 0.0);
    let mut whole = project.clone();
    set(&mut whole, clip, PhysicsKnob::Pieces, choice("whole"));
    let own = whole.clip(clip).unwrap();
    assert!(!own.falls_apart());
    let look = own.posed_look_at(seconds(2.0), &whole.sights_of(clip, &knowledge));
    assert_eq!(look.style.rotation, 90.0);
}

/// Физика — только у того, у кого есть край. Сила физику не теряет и телом не становится.
#[test]
fn physics_goes_only_where_it_makes_sense() {
    let mut project = Project::new(Default::default());
    let wind = put(
        &mut project,
        ClipSpec::force(ForceKind::Wind, range(0.0, 4.0)),
    );
    assert_eq!(
        project.set_clip_physics(wind, None),
        Err(ClipOpError::PhysicsRejected)
    );
    assert_eq!(
        project.set_clip_physics(wind, Some(solid())),
        Err(ClipOpError::PhysicsRejected)
    );
    let values = [(PhysicsKnob::Acts.id(), PhysicsRole::Solid.value())];
    assert!(project.set_physics_values(wind, &values.into()).is_err());
    let clip = boxed(&mut project);
    let force = Physics::new(PhysicsRole::Force(ForceKind::Wind));
    assert_eq!(
        project.set_clip_physics(clip, Some(force)),
        Err(ClipOpError::PhysicsRejected)
    );
    assert_eq!(
        project.set_clip_physics(clip, None),
        Ok(EditOutcome::Changed)
    );
}

/// Кого назвали, того помнят и после разреза: обе половины — один предмет.
#[test]
fn a_named_object_stays_named_when_it_is_cut() {
    let mut project = Project::new(Default::default());
    let (ball, wall) = (boxed(&mut project), boxed(&mut project));
    project.toggle_physics_name(ball, wall).unwrap();
    let right = project.split_clip(wall, seconds(3.0)).unwrap();
    let named = |project: &Project| project.clip(ball).unwrap().physics().unwrap().named().len();
    assert_eq!(named(&project), 2);
    let physics = project.clip(right).unwrap().physics();
    assert!(physics.is_some_and(Physics::is_solid), "физика у обеих");
    project.toggle_physics_name(ball, right).unwrap();
    assert_eq!(named(&project), 1);
    project
        .delete_clips(
            &[wall],
            GapPolicy::Keep,
            LinkPolicy::IgnoreLinks,
            &Knowledge::default(),
        )
        .unwrap();
    project.drop_lost_parents_everywhere();
    assert_eq!(named(&project), 0, "убранного не помнят");
}

/// Вес, отскок и сцепление ставятся на ключи, как любая ручка.
#[test]
fn physics_knobs_take_keys() {
    let mut project = Project::new(Default::default());
    let clip = boxed(&mut project);
    let bounce = KeyframeParameter::Physics(PhysicsKnob::Bounce.id());
    for (at, value) in [(0.0, 0.0), (2.0, 100.0)] {
        project
            .set_clip_keyframe(clip, bounce, seconds(at), KnobValue::Number(value))
            .unwrap();
    }
    let own = project.clip(clip).unwrap();
    let physics = own.physics().unwrap();
    assert_eq!(physics.number_at(PhysicsKnob::Bounce, seconds(1.0)), 50.0);
    assert_eq!(own.animated_parameters(), [bounce]);
    assert_eq!(
        own.parameter_label(bounce).as_deref(),
        Some("Physics: Bounce")
    );
}

/// Вид силы меняют в инспекторе: имя и направление едут за ним, пока их не тронули.
#[test]
fn a_force_changes_its_kind_name_and_usual_direction() {
    let mut project = Project::new(Default::default());
    let force = put(
        &mut project,
        ClipSpec::force(ForceKind::Vortex, range(0.0, 5.0)),
    );
    let turn = |project: &Project| {
        let physics = project.clip(force).unwrap().physics().unwrap();
        physics.number_at(PhysicsKnob::Direction, Time::ZERO)
    };
    project.set_force_kind(force, ForceKind::Wind).unwrap();
    assert_eq!(project.clip(force).unwrap().name(), "Wind");
    assert_eq!(turn(&project), 0.0);
    project.set_force_kind(force, ForceKind::Gravity).unwrap();
    assert_eq!(turn(&project), 90.0);
    set(&mut project, force, PhysicsKnob::Direction, 45.0.into());
    project.set_force_kind(force, ForceKind::Wind).unwrap();
    assert_eq!(turn(&project), 45.0);
    let body = boxed(&mut project);
    assert!(project.set_force_kind(body, ForceKind::Wind).is_err());
}

/// Частицы от ударов ложатся своим клипом, меняются на другие и уходят, а сам предмет остаётся как был.
#[test]
fn hits_release_one_kind_of_particles_at_a_time() {
    let mut project = Project::new(Default::default());
    let body = boxed(&mut project);
    let frame = project.settings().frame_size();
    let spec = |name: &str| {
        let preset = ParticlePreset::find(property::Id::new(name).unwrap()).unwrap();
        ClipSpec::simulation(name, preset.at_hits_of(body, frame), range(1.0, 5.0))
    };
    for name in ["sparks", "dust"] {
        project
            .release_at_hits(body, Some(spec(name)), &Knowledge::default())
            .unwrap();
        let released = project.hit_particles_of(body);
        assert_eq!(released.len(), 1);
        assert_eq!(released[0].name(), name);
    }
    project
        .release_at_hits(body, None, &Knowledge::default())
        .unwrap();
    assert!(project.hit_particles_of(body).is_empty());
    assert!(project.clip(body).unwrap().physics().is_some());
}

/// Бьётся то, что видно: силуэт, показанный для снега, осколкам край не режет, а своя маска клипа — режет.
#[test]
fn what_breaks_is_the_picture_and_not_the_hidden_silhouette() {
    let mut project = Project::new(Default::default());
    let clip = boxed(&mut project);
    for owner in [MaskOwner::Silhouette, MaskOwner::Clip] {
        let template = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
        let edit = MaskEdit::Add { owner, template };
        project
            .edit_clip_mask(clip, edit, &Knowledge::default())
            .unwrap();
    }
    let shapes = |project: &Project| {
        let own = project.clip(clip).unwrap();
        let (hidden, seen) = (own.silhouette().clone(), own.masks().clone());
        let body = own.body_masks().clone();
        (body == hidden, body == seen)
    };
    assert_eq!(shapes(&project), (true, false));
    set(&mut project, clip, PhysicsKnob::Acts, choice("brittle"));
    assert_eq!(shapes(&project), (false, true));
}
