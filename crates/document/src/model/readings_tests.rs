#![allow(clippy::unwrap_used)]
//! Готовое чтение отдают снова, пока не сменилось то, из чего оно сделано.
use super::*;
use crate::model::{
    ear::HeardSounds,
    fixtures::{Fixture, FixtureId},
    knowledge::Told,
    mask::MaskVector,
    physics::{Bodies, LinkKind, Physics, PhysicsRole},
    project::{ClipSpec, FrameEdit, TrackKind},
    ruler,
    settings::FrameAspectPreset,
    shape::{LineEnd, Shape, ShapeKind},
    steadiness::{Steadiness, SteadyPath, SteadyPicture},
    test_support_bodies::Hangs,
    time::Time,
    tracking::scene::Scene,
};

fn project_with_a_format() -> (Project, Place) {
    let mut project = Fixture::load(FixtureId::MixedMedia).into_project();
    let place = add_a_format(&mut project);
    (project, place)
}

fn add_a_format(project: &mut Project) -> Place {
    let add = FrameEdit::Add {
        size: FrameAspectPreset::Portrait.frame_size(),
        name: String::new(),
    };
    project.edit_formats(add).unwrap();
    let format = project.formats().iter().next().unwrap().id();
    Place {
        format: Some(format),
        ..Place::MAIN
    }
}

/// Раскладку чужого формата считают один раз, сколько бы её ни спрашивали.
#[test]
fn a_reading_is_made_once() {
    let (project, vertical) = project_with_a_format();
    let nothing = Knowledge::default();
    let mut readings = Readings::default();
    let first = readings.read(&project, vertical, &nothing).unwrap();
    let main = readings.read(&project, Place::MAIN, &nothing).unwrap();
    assert_ne!(first.settings().frame_size(), main.settings().frame_size());
    assert_eq!(main.place(), Place::MAIN);
    // Другой снимок того же документа в памяти — то же самое чтение.
    let again = readings.read(&project.clone(), vertical, &nothing).unwrap();
    assert!(Arc::ptr_eq(&first, &again));
}

/// Пока рука ведёт клип, показанное меняется каждый кадр, а то, от чего считают перетаскивание, читают один раз.
#[test]
fn the_base_of_a_drag_is_read_once() {
    let (base, vertical) = project_with_a_format();
    let nothing = Knowledge::default();
    let mut readings = Readings::default();
    let known = readings.read(&base, vertical, &nothing).unwrap();
    for ticks in 1..4 {
        let mut shown = base.clone();
        shown.add_marker(Time::from_ticks(ticks)).unwrap();
        let shown = readings.read(&shown, vertical, &nothing).unwrap();
        assert_eq!(shown.markers().len(), known.markers().len() + 1);
        let again = readings.read(&base, vertical, &nothing).unwrap();
        assert!(Arc::ptr_eq(&known, &again), "кадр {ticks}");
    }
}

/// Правка и новый звук делают чтение другим, а тела — нет: их считают уже по готовому чтению.
#[test]
fn a_reading_follows_the_document_and_the_sound() {
    let (mut project, vertical) = project_with_a_format();
    let nothing = Knowledge::default();
    let mut readings = Readings::default();
    let first = readings.read(&project, vertical, &nothing).unwrap();
    let landed = nothing.with_bodies(&project, None);
    let same = readings.read(&project, vertical, &landed).unwrap();
    assert!(Arc::ptr_eq(&first, &same));

    let file = project.media_sources()[0].content_key();
    let heard = nothing.with_heard(HeardSounds::default().with(file, None));
    let louder = readings.read(&project, vertical, &heard).unwrap();
    assert!(!Arc::ptr_eq(&first, &louder));

    project.add_marker(Time::ZERO).unwrap();
    let edited = readings.read(&project, vertical, &nothing).unwrap();
    assert_eq!(edited.markers().len(), first.markers().len() + 1);
}

/// Кадр, который стабилизация сдвинула вправо на десятую его ширины.
#[derive(Debug)]
struct Shifted;

impl essence::Essence for Shifted {
    fn tell(&self, words: &mut essence::Words<'_>) {
        words.word("Shifted");
    }
}

const SHIFT: MaskVector = MaskVector::new(0.1, 0.0);

impl SteadyPath for Shifted {
    fn place(&self, _: Time, point: MaskVector) -> MaskVector {
        point.plus(SHIFT)
    }

    fn origin(&self, _: Time, point: MaskVector) -> MaskVector {
        point.minus(SHIFT)
    }

    fn turn(&self, _: Time) -> (f32, f32) {
        (1.0, 0.0)
    }
}

/// Стрелка держится за предмет на стабилизированном ролике. Путь камеры посчитали, когда вертикальный формат уже
/// прочли: стрелка встаёт туда же, где встала бы, будь он известен сразу.
#[test]
fn a_late_camera_path_moves_what_holds_on_to_the_picture() {
    let mut scene = Scene::new();
    let arrow = scene.add_arrow();
    for end in LineEnd::BOTH {
        scene.hold_end(arrow, end, 5.0);
    }
    let nothing = Knowledge::default();
    let wish = Some(Steadiness::default());
    scene.project.set_clip_steadiness(scene.clip, wish).unwrap();
    let vertical = add_a_format(&mut scene.project);
    let order = scene.project.steady_order_of(scene.clip).unwrap();
    let question = scene.project.steady_question(order).unwrap();
    let path = SteadyPicture::new(Arc::new(Shifted));
    let pictures = [(question, Told::Exact(Some(path)))].into_iter().collect();
    let steadied = nothing.with_steady_pictures(pictures);

    let place = |seen: &Project| {
        let style = seen.clip(arrow).unwrap().style();
        (style.pos_x, style.pos_y)
    };
    let mut readings = Readings::default();
    let early = readings.read(&scene.project, vertical, &nothing).unwrap();
    let late = readings.read(&scene.project, vertical, &steadied).unwrap();
    let known = Readings::default().read(&scene.project, vertical, &steadied);
    assert_eq!(place(&late), place(&known.unwrap()));
    assert_ne!(place(&late), place(&early));
}

/// Верёвка держится обоими концами за предмет на съёмке и провисает. В вертикальном кадре она стоит там, где стояла бы без
/// расчёта, что бы он ни ответил: иначе раскладка зависела бы от того, что по ней самой и посчитали.
#[test]
fn a_fall_does_not_move_the_layout() {
    let mut scene = Scene::new();
    let nothing = Knowledge::default();
    let range = scene.project.clip(scene.clip).unwrap().timeline();
    let middle = Time::from_ticks(range.end().ticks() / 2);
    let frame = scene.project.settings().frame_size();
    let track = scene.project.add_track(TrackKind::Text, "");
    let spec = ClipSpec::shape(Shape::fitting(ShapeKind::Line, frame), range);
    let spec = spec.with_physics(Physics::new(PhysicsRole::Link(LinkKind::Rope)));
    let rope = scene.project.add_clip(track, spec).unwrap();
    for end in LineEnd::BOTH {
        scene.hold_end(rope, end, 5.0);
    }
    let mut project = scene.project;
    let vertical = add_a_format(&mut project);
    let sagging = [(-200.0, 0.0), (0.0, 400.0), (200.0, 0.0)];
    let sagging = sagging.map(|(x, y)| MaskVector::new(x, y)).to_vec();
    let bodies: Arc<dyn Bodies> = Arc::new(Hangs([sagging].into()));
    let landed = nothing.with_bodies(&project, Some(bodies.clone()));
    let seen = project.seen_from(vertical, &nothing).unwrap();
    let landed = landed.with_bodies(&seen, Some(bodies));
    let measured = |knowledge| ruler::area_on_frame(&project, &[rope], middle, knowledge);
    assert_ne!(measured(&landed), measured(&nothing), "верёвка провисла");
    let place = |knowledge: &Knowledge| {
        let seen = project.seen_from(vertical, knowledge).unwrap();
        seen.clip(rope).unwrap().style().clone()
    };
    assert_eq!(place(&landed), place(&nothing));
}

/// Пропавшее место — отказ, и запомненное им не портится.
#[test]
fn a_lost_place_is_a_refusal() {
    let (mut project, vertical) = project_with_a_format();
    let nothing = Knowledge::default();
    let mut readings = Readings::default();
    readings.read(&project, vertical, &nothing).unwrap();
    let format = vertical.format.unwrap();
    project.edit_formats(FrameEdit::Remove(format)).unwrap();
    let lost = readings.read(&project, vertical, &nothing);
    assert_eq!(lost.err(), Some(PlaceGone::Format(format)));
}
