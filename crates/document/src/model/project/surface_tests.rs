//! Титр на поверхности предмета: ложится по углам, не прыгает и снимается обратно.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    keyframe::StyleParameter,
    mask::MaskVector,
    project::{ClipOpError, TrackingEdit},
    tracking::{
        FitEdit, Outline,
        scene::{OUTLINE, Scene, WIDTH, seconds, tilted_corners},
    },
};

fn on_frame(corners: Corners) -> Corners {
    corners.map(|corner| corner.times(WIDTH))
}

fn worst(first: Corners, second: Corners) -> f32 {
    let away = first.0.iter().zip(second.0);
    away.map(|(one, other)| one.minus(other).length())
        .fold(0.0, f32::max)
}

fn laid(scene: &Scene, at: f64) -> Projection {
    let title = scene.project.clip(scene.title).unwrap();
    title.laid_at(
        seconds(at),
        &scene.project.sights_of(scene.title, &Knowledge::default()),
    )
}

/// Где на экране середина титра и его точка, отстоящая от неё на `aside`.
fn shown(scene: &Scene, at: f64, aside: MaskVector) -> MaskVector {
    let look = scene.title_at(at);
    let grown = aside.times(look.scale / 100.0).turned(look.rotation);
    let place = MaskVector::new(look.pos_x, look.pos_y).plus(grown);
    projected(&laid(scene, at), place).unwrap()
}

fn switch(scene: &mut Scene, at: f64, change: impl FnOnce(&mut Follow)) {
    let title = scene.project.clip(scene.title).unwrap();
    let mut follow = *title.follow().unwrap();
    change(&mut follow);
    let edit = TrackingEdit::Follow {
        clip: scene.title,
        follow: Some(follow),
        seen_at: seconds(at),
    };
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .unwrap();
}

#[test]
fn what_covers_the_object_keeps_covering_it_when_it_turns_away() {
    let mut scene = Scene::tilting();
    scene.follow_from(0.0, |follow| follow.surface = true);
    let at_first = on_frame(OUTLINE.corners());
    for at in [0.0, 2.0, 7.0] {
        let laid = laid(&scene, at);
        let covered = at_first.map(|corner| projected(&laid, corner).unwrap());
        let known = on_frame(tilted_corners(at));
        assert!(worst(covered, known) < 0.05, "{at}: {covered:?}");
    }
    assert_eq!(
        scene.title_at(4.5).opacity,
        0.0,
        "спрятан вместе с предметом"
    );
    // Ручки остались как были: наклон живёт отдельно от них.
    assert_eq!(scene.title_at(7.0).scale, scene.title_at(0.0).scale);
}

#[test]
fn laying_down_and_lifting_up_do_not_move_the_title() {
    let mut scene = Scene::tilting();
    scene.follow_from(0.0, |_| {});
    let middle = MaskVector::ZERO;
    let before = shown(&scene, 3.0, middle);
    switch(&mut scene, 3.0, |follow| follow.surface = true);
    assert!(shown(&scene, 3.0, middle).minus(before).length() < 0.05);
    let edge = MaskVector::new(100.0, 0.0);
    let flat = shown(&scene, 3.0, edge).minus(before).length();
    assert!((flat - 100.0).abs() < 0.1, "{flat}");

    let (middle_later, edge_later) = (shown(&scene, 8.0, middle), shown(&scene, 8.0, edge));
    switch(&mut scene, 8.0, |follow| follow.surface = false);
    assert_eq!(laid(&scene, 8.0), Projection::STILL);
    assert!(shown(&scene, 8.0, middle).minus(middle_later).length() < 0.05);
    // Размер остаётся почти тем же: наклон снят, а масштаб середины сохранён.
    let miss = shown(&scene, 8.0, edge).minus(edge_later).length();
    assert!(miss < 25.0, "{miss}");
}

#[test]
fn keys_of_the_title_survive_the_switch() {
    let mut scene = Scene::tilting();
    scene.follow_from(0.0, |_| {});
    let title = scene.title;
    let clip = scene.project.editable_clip_mut(title).unwrap();
    let keys = &mut clip.keyframes;
    keys.numbers_mut()
        .upsert(StyleParameter::PositionX, seconds(1.0), 40.0)
        .unwrap();
    let known = *scene.project.clip(title).unwrap().follow().unwrap();
    switch(&mut scene, 3.0, |follow| follow.surface = true);
    let follow = *scene.project.clip(title).unwrap().follow().unwrap();
    assert_eq!(follow.home_corners, known.home_corners);
}

#[test]
fn corners_put_on_the_picture_lay_the_title_along_them() {
    let mut scene = Scene::tilting();
    scene.follow_from(0.0, |follow| follow.surface = true);
    // На третьей секунде человек показал, где углы этикетки.
    let label = Corners(
        [
            (-400.0, 0.0),
            (-150.0, 30.0),
            (-160.0, 110.0),
            (-390.0, 130.0),
        ]
        .map(|(x, y): (f32, f32)| MaskVector::new(x, y)),
    );
    let object = scene.project.tracked_objects().get(scene.object).unwrap();
    let place = |scene: &Scene, corners| {
        let project = &scene.project;
        let object = project.tracked_objects().get(scene.object).unwrap();
        let shown = project.object_on_clip(
            scene.clip,
            object.path(),
            object.outline(),
            &Knowledge::default(),
        );
        shown.unwrap().surface_at(seconds(3.0), corners).unwrap()
    };
    assert!(worst(place(&scene, None), on_frame(tilted_corners(3.0))) < 0.05);
    let shown = scene
        .project
        .object_on_clip(
            scene.clip,
            object.path(),
            object.outline(),
            &Knowledge::default(),
        )
        .unwrap();
    let corners = shown.surface_from_frame(seconds(3.0), label);
    assert!(worst(place(&scene, corners), label) < 0.1);

    let object = scene.object;
    let edit = TrackingEdit::Surface {
        object,
        edit: FitEdit::Put {
            at: seconds(3.0),
            corners: corners.unwrap(),
        },
    };
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .unwrap();
    // Прямой титр теперь виден в перспективе: его левый край ближе и крупнее правого.
    let height = |x: f32| {
        let end = |y: f32| shown_at(&scene, MaskVector::new(x, y));
        end(40.0).minus(end(-40.0)).length()
    };
    assert!(height(-100.0) > height(100.0) * 1.1);

    let [a, b, c, d] = label.0;
    let edit = TrackingEdit::Surface {
        object,
        edit: FitEdit::Put {
            at: seconds(3.0),
            corners: Corners([b, a, c, d]),
        },
    };
    assert_eq!(
        scene.project.edit_tracking(edit, &Knowledge::default()),
        Err(ClipOpError::FollowRejected)
    );
}

/// Углы, которые должны встать на кадр `at`, — правка для документа.
fn put(scene: &mut Scene, at: f64, on_screen: Corners) {
    let object = scene.project.tracked_objects().get(scene.object).unwrap();
    let shown = scene
        .project
        .object_on_clip(
            scene.clip,
            object.path(),
            object.outline(),
            &Knowledge::default(),
        )
        .unwrap();
    let edit = FitEdit::Put {
        at: seconds(at),
        corners: shown.surface_from_frame(seconds(at), on_screen).unwrap(),
    };
    let object = scene.object;
    let edit = TrackingEdit::Surface { object, edit };
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .unwrap();
}

#[test]
fn a_fix_in_the_middle_moves_the_title_there_and_nowhere_before() {
    let mut scene = Scene::tilting();
    scene.follow_from(0.0, |follow| follow.surface = true);
    put(&mut scene, 1.0, on_frame(tilted_corners(1.0)));
    let middle = MaskVector::ZERO;
    let before = [1.0, 2.0, 3.0].map(|at| shown(&scene, at, middle));
    // К третьей секунде трекер уплыл на тридцать пикселей: человек вернул углы на место.
    let away = MaskVector::new(30.0, 0.0);
    let fixed = on_frame(tilted_corners(3.0)).map(|corner| corner.plus(away));
    put(&mut scene, 3.0, fixed);
    let after = [1.0, 2.0, 3.0].map(|at| shown(&scene, at, middle));
    let moved = |index: usize| after[index].minus(before[index]).x;
    assert!(moved(0).abs() < 0.05, "{}", moved(0));
    assert!((moved(1) - 15.0).abs() < 1.5, "{}", moved(1));
    assert!((moved(2) - 30.0).abs() < 0.5, "{}", moved(2));
}

#[test]
fn another_project_size_keeps_the_title_on_its_place_of_the_surface() {
    let mut scene = Scene::tilting();
    scene.follow_from(0.0, |follow| follow.surface = true);
    let share = |scene: &Scene, width: f32| {
        let corners = tilted_corners(3.0).map(|corner| corner.times(width));
        let square = projection::Quad::upright([0.0, 0.0], [1.0, 1.0]);
        let back = Projection::between(&corners.into(), &square).unwrap();
        projected(&back, shown(scene, 3.0, MaskVector::ZERO)).unwrap()
    };
    let before = share(&scene, WIDTH);
    let frame = crate::model::settings::FrameSize::new(3840, 2160).unwrap();
    let settings = scene.project.settings().with_frame_size(frame);
    scene.project.set_settings(settings);
    let after = share(&scene, 3840.0);
    assert!(after.minus(before).length() < 1e-3, "{before:?} {after:?}");
}

fn shown_at(scene: &Scene, aside: MaskVector) -> MaskVector {
    shown(scene, 0.0, aside)
}

#[test]
fn an_outline_drawn_over_a_laid_picture_is_found_under_the_tilt() {
    // Рамка на картинке, которая сама лежит в перспективе, возвращается на своё место.
    let scene = Scene::tilting();
    let clip = scene.project.clip(scene.clip).unwrap();
    let sights = scene.project.sights_of(scene.clip, &Knowledge::default());
    let mut picture = clip.picture_at(Time::ZERO, &sights, WIDTH);
    let from = on_frame(OUTLINE.corners());
    let to = on_frame(tilted_corners(9.0));
    picture.laid = Projection::between(&from.into(), &to.into()).unwrap();
    let outline = Outline {
        center: MaskVector::new(-0.18, 0.01),
        ..OUTLINE
    };
    let shown = picture.corners_to_frame(outline.corners());
    let back = picture.corners_to_picture(shown).unwrap();
    assert!(worst(back, outline.corners()) < 1e-5);
    let pose = scene.project.tracked_objects().get(scene.object).unwrap();
    let pose = pose.path().pose_at(Time::ZERO);
    let there = picture.pose_to_frame(&pose);
    let back = picture.pose_to_picture(&there);
    assert!(back.place.minus(pose.place).length() < 1e-5);
    // Наклон в положение не помещается: размер возвращается только приблизительно.
    assert!((back.scale - pose.scale).abs() < 0.05, "{}", back.scale);
}
