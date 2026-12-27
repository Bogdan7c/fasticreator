use super::*;
use crate::model::{
    project::{ClipSpec, LaidArea, TrackKind},
    ruler::{area_on_frame, resting_area},
    shape::{Shape, ShapeKind},
    time::TimeRange,
};
use property::Id;

/// Звезда с копиями и прямоугольник, по краю которого они встанут. Оба сдвинуты с середины кадра.
fn scene() -> (Project, ClipId, ClipId) {
    let mut project = Project::new(Default::default());
    let range = TimeRange::new(Time::ZERO, Time::from_ticks(70_560_000)).unwrap();
    let mut put = |kind, place: MaskVector| {
        let track = project.add_track(TrackKind::Text, "T");
        let clip = project
            .add_clip(track, ClipSpec::shape(Shape::new(kind), range))
            .unwrap();
        let mut style = project.clip(clip).unwrap().style().clone();
        (style.pos_x, style.pos_y) = (place.x, place.y);
        project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
        clip
    };
    let guide = put(ShapeKind::Rectangle, MaskVector::new(200.0, 100.0));
    let star = put(ShapeKind::Star, MaskVector::new(-300.0, 50.0));
    project
        .set_clip_copies(star, Some(Copies::default()))
        .unwrap();
    (project, star, guide)
}

fn arrange(project: &mut Project, clip: ClipId, way: &str) {
    let way = KnobValue::Choice(Id::new(way).unwrap());
    let values = [(CopiesKnob::Arrange.id(), way)];
    project
        .set_copies_values(clip, &values.into(), &Knowledge::default())
        .unwrap();
}

fn follow(project: &mut Project, star: ClipId, guide: ClipId) {
    arrange(project, star, "path");
    project
        .set_copies_guide(star, guide, &Knowledge::default())
        .unwrap();
}

fn seen(project: &Project, clip: ClipId) -> LaidArea {
    area_on_frame(project, &[clip], Time::ZERO, &Knowledge::default()).unwrap()
}

fn assert_near(one: MaskVector, other: MaskVector) {
    // Восемь копий по краю стоят не совсем ровно вокруг его середины.
    assert!(one.minus(other).length() < 25.0, "{one:?} и {other:?}");
}

fn restyled(project: &mut Project, clip: ClipId, change: impl FnOnce(&mut ClipStyle)) {
    let mut style = project.clip(clip).unwrap().style().clone();
    change(&mut style);
    project
        .set_clip_style(clip, style, &Knowledge::default())
        .unwrap();
}

/// Стена встаёт на фигуру, где бы ни был клип, а потом слушается руки: место, масштаб и поворот двигают её
/// целиком. Сброс места возвращает на фигуру.
#[test]
fn the_wall_stands_on_the_shape_and_then_moves_as_a_whole() {
    let (mut project, star, guide) = scene();
    follow(&mut project, star, guide);
    let on_shape = seen(&project, star);
    assert_near(on_shape.center, seen(&project, guide).center);
    // Точка вращения — в середине фигуры, и редактор это знает: знак посреди стены не мешает её брать.
    let clip = project.clip(star).unwrap();
    let rest = resting_area(&project, clip, Time::ZERO, &Knowledge::default()).unwrap();
    assert!(rest.center.minus(clip.style().pivot).length() < 0.01);

    restyled(&mut project, star, |style| style.pos_x = 80.0);
    let moved = seen(&project, star);
    assert!((moved.center.x - on_shape.center.x - 80.0).abs() < 0.5);
    restyled(&mut project, star, |style| {
        style.pos_x = 0.0;
        style.set_scale_axes(50.0, 50.0);
    });
    let smaller = seen(&project, star);
    assert_near(smaller.center, on_shape.center);
    assert!((smaller.size.x / on_shape.size.x - 0.5).abs() < 0.05);
}

/// Маленькая повёрнутая звезда на фигуре остаётся такой же: её размер и поворот переходят к каждой копии,
/// и стена не меньше самой фигуры.
#[test]
fn own_size_and_turn_go_to_every_copy() {
    let (mut project, star, guide) = scene();
    restyled(&mut project, star, |style| {
        style.set_scale_axes(25.0, 25.0);
        style.rotation = 30.0;
    });
    follow(&mut project, star, guide);
    let clip = project.clip(star).unwrap();
    assert_eq!(
        (clip.style().scale_x(), clip.style().rotation),
        (100.0, 0.0)
    );
    let own = |knob| clip.copies().unwrap().number_at(knob, Time::ZERO);
    assert_eq!(own(CopiesKnob::EachSize), 25.0);
    // Расстояния уменьшились вместе со звездой: внутри фигуры сетка остаётся такой же частой.
    let spacing = |copies: &Copies| copies.vector_at(CopiesKnob::Spacing, Time::ZERO).x;
    let usual = spacing(&Copies::default());
    assert_eq!(spacing(clip.copies().unwrap()), usual / 4.0);
    assert_eq!(own(CopiesKnob::EachTurn), 30.0);
    assert!(seen(&project, star).size.x >= seen(&project, guide).size.x * 0.95);
}

/// Группа везёт и фигуру, и стену, но сдвиг у них один, а не двойной.
#[test]
fn a_group_carries_the_wall_once() {
    let (mut project, star, guide) = scene();
    follow(&mut project, star, guide);
    let group = project
        .group_clips(
            &[star, guide],
            MaskVector::ZERO,
            Time::ZERO,
            &Knowledge::default(),
        )
        .unwrap();
    let before = seen(&project, star).center;
    restyled(&mut project, group, |style| style.pos_x += 120.0);
    let after = seen(&project, star).center;
    assert!(
        (after.x - before.x - 120.0).abs() < 0.5,
        "{before:?} {after:?}"
    );
}

/// Обратно в сетку стена встаёт на том же месте и вертится вокруг своей середины.
#[test]
fn a_grid_stays_where_the_shape_was() {
    let (mut project, star, guide) = scene();
    follow(&mut project, star, guide);
    let on_shape = seen(&project, star).center;
    arrange(&mut project, star, "grid");
    assert_near(seen(&project, star).center, on_shape);
    assert_eq!(project.clip(star).unwrap().style().pivot, MaskVector::ZERO);
}

/// Копии встают только по фигуре, и не по самому себе.
#[test]
fn only_another_shape_leads_copies() {
    let (mut project, star, guide) = scene();
    let own = project.set_copies_guide(star, star, &Knowledge::default());
    assert_eq!(own, Err(ClipOpError::GuideRejected));
    project.set_clip_copies(star, None).unwrap();
    let alone = project.set_copies_guide(star, guide, &Knowledge::default());
    assert_eq!(alone, Err(ClipOpError::CopiesRejected));
}

/// Первой предлагают одиночную фигуру, даже если размноженная лежит ближе.
#[test]
fn a_single_shape_is_offered_before_a_wall() {
    let (mut project, star, guide) = scene();
    let range = project.clip(star).unwrap().timeline();
    let track = project.add_track(TrackKind::Text, "T");
    let dot = ClipSpec::shape(Shape::new(ShapeKind::Ellipse), range);
    let dot = project.add_clip(track, dot).unwrap();
    let offered = project.guides_for(dot);
    let offered: Vec<ClipId> = offered.iter().map(|shape| shape.id()).collect();
    assert_eq!(offered, [guide, star]);
}

/// Стена меняет свои точки, когда встаёт на фигуру и уходит с неё, а зона на экране остаётся там же.
#[test]
fn zones_stay_on_the_screen_when_the_wall_changes_its_guide() {
    let (mut project, star, guide) = scene();
    restyled(&mut project, star, |style| {
        style.set_scale_axes(50.0, 50.0);
        style.rotation = 30.0;
    });
    project
        .add_copies_zone(star, MaskVector::new(120.0, -60.0), 80.0)
        .unwrap();
    let on_screen = |project: &Project| {
        let clip = project.clip(star).unwrap();
        let zone = clip.copies().unwrap().zones_at(Time::ZERO)[0];
        let middle = clip.style().on_frame(zone.place);
        let edge = zone.place.plus(MaskVector::new(zone.reach().x, 0.0));
        (middle, clip.style().on_frame(edge).minus(middle).length())
    };
    let before = on_screen(&project);
    follow(&mut project, star, guide);
    let on_shape = on_screen(&project);
    assert_near(on_shape.0, before.0);
    assert!(
        (on_shape.1 - before.1).abs() < 0.5,
        "{on_shape:?} {before:?}"
    );
    arrange(&mut project, star, "grid");
    assert_near(on_screen(&project).0, before.0);
}

/// Зона бывает только у копий.
#[test]
fn a_zone_needs_copies() {
    let (mut project, _, guide) = scene();
    let added = project.add_copies_zone(guide, MaskVector::ZERO, 10.0);
    assert_eq!(added, Err(ClipOpError::CopiesRejected));
}
