//! Конец линии, который едет за предметом.
use super::*;
use crate::model::{
    clip_style::ClipStyle,
    mask::MaskVector,
    project::{ClipSpec, TrackKind},
    shape::{LineEnd, ShapeEdit, ShapeKind, ShapeKnob},
    time::TimeRange,
    tracking::scene::{Scene, WIDTH, pose, seconds},
};

/// Насколько предмет ушёл в кадре проекта между двумя моментами.
fn passed(from: f64, to: f64) -> MaskVector {
    pose(to).place.minus(pose(from).place).times(WIDTH)
}

fn near(one: MaskVector, other: MaskVector) {
    assert!(one.minus(other).length() < 0.5, "{one:?} вместо {other:?}");
}

/// Привязанный конец едет за предметом, второй стоит, и в миг привязки ничего не дёргается.
#[test]
fn a_tied_end_goes_with_the_object_and_the_other_one_stays() {
    let mut scene = Scene::new();
    let line = scene.add_arrow();
    let still = scene.end_at(line, LineEnd::Start, 1.0);
    let held = scene.end_at(line, LineEnd::Finish, 1.0);
    scene.hold_end(line, LineEnd::Finish, 1.0);
    near(scene.end_at(line, LineEnd::Finish, 1.0), held);
    let later = scene.end_at(line, LineEnd::Finish, 3.0);
    let growth = pose(3.0).scale / pose(1.0).scale;
    let away = held.minus(pose(1.0).place.times(WIDTH));
    near(later, pose(3.0).place.times(WIDTH).plus(away.times(growth)));
    assert!(passed(1.0, 3.0).length() > 20.0, "предмет и правда едет");
    near(scene.end_at(line, LineEnd::Start, 3.0), still);
}

/// Увеличенный и повёрнутый клип конец с предмета не уводит.
#[test]
fn a_turned_clip_keeps_its_end_on_the_object() {
    let mut scene = Scene::new();
    let line = scene.add_arrow();
    let mut style = scene.project.clip(line).unwrap().style().clone();
    style.set_scale_axes(50.0, 50.0);
    style.rotation = 40.0;
    scene
        .project
        .set_clip_style(line, style, &Knowledge::default())
        .unwrap();
    let held = scene.end_at(line, LineEnd::Finish, 1.0);
    let away = held.minus(pose(1.0).place.times(WIDTH));
    scene.hold_end(line, LineEnd::Finish, 1.0);
    let growth = pose(3.5).scale / pose(1.0).scale;
    let wanted = pose(3.5).place.times(WIDTH).plus(away.times(growth));
    near(scene.end_at(line, LineEnd::Finish, 3.5), wanted);
}

/// Отпущенный конец остаётся там, где его видят; без предмета привязки тоже нет.
#[test]
fn a_released_end_stays_where_it_is_seen() {
    let mut scene = Scene::new();
    let line = scene.add_arrow();
    scene.hold_end(line, LineEnd::Finish, 1.0);
    let seen = scene.end_at(line, LineEnd::Finish, 3.0);
    let start = scene.end_at(line, LineEnd::Start, 3.0);
    let release = TrackingEdit::HoldEnd {
        clip: line,
        end: LineEnd::Finish,
        follow: None,
        seen_at: seconds(3.0),
    };
    scene
        .project
        .edit_tracking(release, &Knowledge::default())
        .unwrap();
    near(scene.end_at(line, LineEnd::Finish, 3.0), seen);
    near(scene.end_at(line, LineEnd::Finish, 7.0), seen);
    near(scene.end_at(line, LineEnd::Start, 3.0), start);

    scene.hold_end(line, LineEnd::Start, 1.0);
    let object = scene.object;
    let remove = TrackingEdit::Remove { object };
    scene
        .project
        .edit_tracking(remove, &Knowledge::default())
        .unwrap();
    let shape = scene.project.clip(line).unwrap().shape().unwrap();
    assert_eq!(shape.ties(), &[None, None]);
}

/// Рука ставит привязанный конец туда, куда привела, и он по-прежнему едет.
#[test]
fn a_tied_end_can_still_be_moved_by_hand() {
    let mut scene = Scene::new();
    let line = scene.add_arrow();
    scene.hold_end(line, LineEnd::Finish, 1.0);
    let hand = MaskVector::new(333.0, -120.0);
    let sights = scene.project.sights_of(line, &Knowledge::default());
    let clip = scene.project.clip(line).unwrap();
    let place = clip.end_for_shown(LineEnd::Finish, hand, seconds(3.0), &sights);
    let edit = ShapeEdit::Values([(ShapeKnob::To.id(), place.into())].into());
    scene.project.edit_clip_shape(line, edit).unwrap();
    near(scene.end_at(line, LineEnd::Finish, 3.0), hand);
    assert!(
        scene
            .end_at(line, LineEnd::Finish, 6.0)
            .minus(hand)
            .length()
            > 5.0
    );
}

/// У прямоугольника концов нет, и привязывать нечего.
#[test]
fn only_a_line_has_ends_to_tie() {
    let mut scene = Scene::new();
    let (clip, end) = (scene.title, LineEnd::Start);
    let follower = Follower::LineEnd { clip, end };
    let at = seconds(1.0);
    assert_eq!(
        scene
            .project
            .follow_from_here(follower, scene.object, at, &Knowledge::default()),
        None
    );
    let follow = scene.project.follow_from_here(
        Follower::Clip(clip),
        scene.object,
        at,
        &Knowledge::default(),
    );
    let edit = TrackingEdit::HoldEnd {
        clip,
        end,
        follow,
        seen_at: at,
    };
    assert_eq!(
        scene.project.edit_tracking(edit, &Knowledge::default()),
        Err(ClipOpError::ShapeExpected)
    );
}

/// Линия с концом на предмете стоит в ряду за соседом. Мерить её по уведённому концу нельзя: где он, видно, только когда она уже встала, и окно
/// раньше на этом падало.
#[test]
fn a_line_with_a_tied_end_stands_beside_another_clip() {
    let mut scene = Scene::new();
    let line = scene.add_arrow();
    scene.hold_end(line, LineEnd::Finish, 1.0);
    let range = TimeRange::new(seconds(0.0), seconds(10.0)).unwrap();
    // Поодаль: лежащие внахлёст встали бы вплотную.
    let away = ClipStyle {
        pos_x: 700.0,
        pos_y: -400.0,
        ..ClipStyle::default()
    };
    let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range).with_style(away);
    let track = scene.project.add_track(TrackKind::Text, "Plates");
    let plate = scene.project.add_clip(track, plate).unwrap();
    let free = scene.end_at(line, LineEnd::Start, 1.0);
    let tied = scene.end_at(line, LineEnd::Finish, 1.0);
    let now = scene
        .project
        .beside_now(line, plate, seconds(1.0), &scene.knowledge);
    let placed = scene
        .project
        .set_clip_beside(line, now, seconds(1.0), &scene.knowledge);
    assert_eq!(placed, Ok(EditOutcome::Changed));
    let ends = |scene: &Scene| LineEnd::BOTH.map(|end| scene.end_at(line, end, 1.0));
    let stood = ends(&scene);
    for (now, before) in stood.into_iter().zip([free, tied]) {
        // Просвет помнят целым числом точек.
        let jump = now.minus(before);
        assert!(jump.length() <= 1.0, "линия прыгнула на {jump:?}");
    }
    // Сосед ушёл, и линия идёт за ним.
    let mut style = scene.project.clip(plate).unwrap().style().clone();
    style.pos_x += 40.0;
    style.pos_y += 40.0;
    scene
        .project
        .set_clip_style(plate, style, &scene.knowledge)
        .unwrap();
    for (now, before) in ends(&scene).into_iter().zip(stood) {
        let went = now.minus(before);
        assert!(went.length() > 30.0, "за соседом не пошла: {went:?}");
    }
}
