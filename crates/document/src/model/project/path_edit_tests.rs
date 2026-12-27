//! Путь и точка вращения у настоящего клипа.
use super::*;
use crate::model::{
    clip_style::ClipStyle,
    keyframe::KeyframeParameter,
    tracking::scene::{Scene, seconds},
};

fn v(x: f32, y: f32) -> MaskVector {
    MaskVector::new(x, y)
}

fn title(scene: &Scene) -> &Clip {
    scene.project.clip(scene.title).unwrap()
}

/// Где на экране точка клипа `place`, заданная от его середины без увеличения и поворота.
fn on_screen(style: &ClipStyle, place: MaskVector) -> MaskVector {
    let grown = v(
        place.x * style.scale_x() / 100.0,
        place.y * style.scale_y() / 100.0,
    );
    style.middle().plus(grown.turned(style.rotation))
}

/// Клип растёт и вертится вокруг своей точки: сама она стоит на месте.
#[test]
fn the_pivot_itself_does_not_move() {
    let mut style = ClipStyle {
        pos_x: 40.0,
        pos_y: -10.0,
        ..ClipStyle::default()
    };
    style.pivot = v(0.0, 200.0);
    assert_eq!(
        style.middle(),
        v(40.0, -10.0),
        "в покое точка ничего не сдвигает"
    );
    let still = on_screen(&style, style.pivot);
    for (scale, rotation) in [(250.0, 0.0), (30.0, 45.0), (100.0, -170.0)] {
        style.set_scale_axes(scale, scale);
        style.rotation = rotation;
        let moved = on_screen(&style, style.pivot).minus(still).length();
        assert!(moved < 1e-3, "{scale} {rotation}: {moved}");
        assert!(style.middle().minus(v(40.0, -10.0)).length() > 100.0);
    }
}

/// Главная жалоба на Anchor Point: сдвинул точку — слой прыгнул. Здесь картинка стоит, с
/// анимацией места и без неё, и даже когда клип едет за предметом.
#[test]
fn moving_the_pivot_never_moves_the_picture() {
    for (follows, keyed) in [(false, false), (false, true), (true, false), (true, true)] {
        let mut scene = Scene::new();
        if follows {
            scene.follow_from(0.0, |follow| (follow.size, follow.rotation) = (true, true));
        }
        let id = scene.title;
        let mut style = title(&scene).style().clone();
        style.set_scale_axes(180.0, 180.0);
        style.rotation = 30.0;
        scene
            .project
            .set_clip_style(id, style, &Knowledge::default())
            .unwrap();
        if keyed {
            for (at, x) in [(0.0, 0.0), (4.0, 300.0)] {
                let place = v(x, 50.0);
                let position = KeyframeParameter::Position;
                scene
                    .project
                    .set_clip_keyframe(id, position, seconds(at), place)
                    .unwrap();
            }
        }
        let seen_at = seconds(2.0);
        let before = scene.title_at(2.0);
        let start = scene.title_at(0.0);
        scene
            .project
            .set_clip_pivot(id, v(120.0, -60.0), seen_at, &Knowledge::default())
            .unwrap();
        let after = scene.title_at(2.0);
        let corner = v(400.0, 100.0);
        let off = on_screen(&after, corner)
            .minus(on_screen(&before, corner))
            .length();
        assert!(off < 0.02, "едет {follows}, ключи {keyed}: {off}");
        if !follows {
            // Путь сдвинулся целиком, а не в одном ключе: рост и поворот здесь не меняются.
            let start_off =
                on_screen(&scene.title_at(0.0), corner).minus(on_screen(&start, corner));
            assert!(start_off.length() < 0.02);
        }
    }
}

#[test]
fn separate_axes_are_a_switch_with_and_without_keys() {
    let mut scene = Scene::new();
    let (id, project) = (scene.title, &mut scene.project);
    let position = KeyframeParameter::Position;
    assert_eq!(
        project.set_clip_place_axes(id, PlaceAxes::Apart),
        Ok(EditOutcome::Changed)
    );
    assert_eq!(
        project.set_clip_place_axes(id, PlaceAxes::Apart),
        Ok(EditOutcome::Unchanged)
    );
    let refused = project.set_clip_keyframe(id, position, Time::ZERO, v(1.0, 1.0));
    let why = ClipOpError::Keyframe(KeyframeError::ParameterNotAnimated);
    assert_eq!(refused, Err(why));
    project
        .set_clip_place_axes(id, PlaceAxes::Together)
        .unwrap();
    project
        .set_clip_keyframe(id, position, Time::ZERO, v(1.0, 1.0))
        .unwrap();
    project
        .set_clip_keyframe(id, position, seconds(1.0), v(9.0, 5.0))
        .unwrap();
    // Ключ на одной оси не ломает путь молча.
    let axis = StyleParameter::PositionX.into();
    assert_eq!(
        project.set_clip_keyframe(id, axis, Time::ZERO, 5.0),
        Err(why)
    );
    project.set_clip_place_axes(id, PlaceAxes::Apart).unwrap();
    let clip = project.clip(id).unwrap();
    assert_eq!(clip.animated_parameters().len(), 2);
    assert_eq!(
        clip.evaluated_style_at(clip.key_on_timeline(seconds(0.5)))
            .pos_x,
        5.0
    );
}

/// Последний ключ пути уходит — клип остаётся там, где его видели.
#[test]
fn the_last_point_leaves_its_place_behind() {
    let mut scene = Scene::new();
    let (id, project) = (scene.title, &mut scene.project);
    let position = KeyframeParameter::Position;
    project
        .set_clip_keyframe(id, position, seconds(1.0), v(70.0, 30.0))
        .unwrap();
    project
        .delete_clip_keyframe(id, position, seconds(1.0))
        .unwrap();
    let clip = project.clip(id).unwrap();
    assert!(!clip.is_animated());
    assert_eq!((clip.style().pos_x, clip.style().pos_y), (70.0, 30.0));
    let nothing = project.edit_clip_path(id, PathEdit::EvenOut);
    assert_eq!(
        nothing,
        Err(ClipOpError::Keyframe(KeyframeError::ParameterNotAnimated))
    );
}
