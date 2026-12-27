//! Укладка на поверхность: картинка встаёт ровно по углам или целиком внутрь.
use super::*;
use crate::model::{
    keyframe::StyleParameter,
    project::TrackingEdit,
    tracking::{
        Corners, FitEdit,
        scene::{Scene, WIDTH, seconds, tilted_corners},
    },
};
use projection::{Projection, Quad};

const AREA: LaidArea = LaidArea {
    center: MaskVector::new(12.0, 200.0),
    size: MaskVector::new(600.0, 150.0),
};

/// Углы области клипа на экране в момент `at`.
fn shown(scene: &Scene, at: f64) -> Corners {
    let clip = scene.project.clip(scene.title).unwrap();
    let sights = scene.project.sights_of(scene.title, &Knowledge::default());
    let look = clip.shown_style_at(seconds(at), &sights);
    let laid = clip.laid_at(seconds(at), &sights);
    let half = AREA.size.times(0.5);
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    Corners(corners.map(|(x, y)| {
        let own = AREA.center.plus(MaskVector::new(half.x * x, half.y * y));
        let own = MaskVector::new(
            own.x * look.scale_x() / 100.0,
            own.y * look.scale_y() / 100.0,
        );
        let place = MaskVector::new(look.pos_x, look.pos_y).plus(own.turned(look.rotation));
        crate::model::tracking::projected(&laid, place).unwrap()
    }))
}

fn on_frame(corners: Corners) -> Corners {
    corners.map(|corner| corner.times(WIDTH))
}

/// Титр, привязанный к наклоняющемуся предмету, чьи углы поставили на кадре `at`.
fn fitted(at: f64) -> Scene {
    let mut scene = Scene::tilting();
    scene.follow_from(0.0, |follow| follow.surface = true);
    let object = scene.object;
    let project = &scene.project;
    let known = project.tracked_objects().get(object).unwrap();
    let host = project
        .host_near(scene.title, object, seconds(at))
        .unwrap()
        .id();
    let shown = project
        .object_on_clip(host, known.path(), known.outline(), &Knowledge::default())
        .unwrap();
    let corners = shown.surface_from_frame(seconds(at), on_frame(tilted_corners(at)));
    let edit = TrackingEdit::Surface {
        object,
        edit: FitEdit::Put {
            at: seconds(at),
            corners: corners.unwrap(),
        },
    };
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .unwrap();
    scene
}

fn lay(scene: &mut Scene, laying: Laying, area: LaidArea) -> Result<(), ClipOpError> {
    let edit = TrackingEdit::Lay {
        clip: scene.title,
        laying,
        area,
        at: seconds(2.0),
    };
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .map(|_| ())
}

#[test]
fn filling_puts_the_corners_on_the_corners_all_the_way() {
    let mut scene = fitted(2.0);
    lay(&mut scene, Laying::Fill, AREA).unwrap();
    for at in [0.0, 2.0, 7.0] {
        let known = on_frame(tilted_corners(at));
        let shown = shown(&scene, at);
        let away = shown.0.iter().zip(known.0);
        let miss = away.map(|(a, b)| a.minus(b).length()).fold(0.0, f32::max);
        assert!(miss < 0.1, "{at}: {miss}");
    }
}

#[test]
fn fitting_inside_keeps_the_proportions_and_the_middle() {
    let mut scene = fitted(2.0);
    lay(&mut scene, Laying::Inside, AREA).unwrap();
    let style = scene.title_at(2.0);
    assert_eq!(style.scale_x(), style.scale_y());
    let square = Quad::upright([0.0, 0.0], [1.0, 1.0]);
    let surface = Projection::between(&square, &on_frame(tilted_corners(2.0)).into()).unwrap();
    let own = surface
        .back()
        .unwrap()
        .apply_quad(&shown(&scene, 2.0).into())
        .unwrap();
    let sides = |axis: usize| own.0.map(|corner| corner[axis]);
    let reach = |numbers: [f64; 4]| numbers.iter().fold(0.0_f64, |far, at| far.max(at.abs()));
    let (across, down) = (reach(sides(0)), reach(sides(1)));
    assert!(
        across.max(down) < 0.46 && across.max(down) > 0.44,
        "{own:?}"
    );
    for axis in [0, 1] {
        assert!(sides(axis).iter().sum::<f64>().abs() < 1e-3, "{own:?}");
    }
}

#[test]
fn keys_stay_and_an_empty_or_unattached_clip_is_refused() {
    let mut scene = fitted(2.0);
    let title = scene.title;
    let before = scene.project.clip(title).unwrap().clone();
    let empty = LaidArea {
        size: MaskVector::ZERO,
        ..AREA
    };
    assert!(lay(&mut scene, Laying::Fill, empty).is_err());
    assert_eq!(scene.project.clip(title).unwrap(), &before);

    let clip = scene.project.editable_clip_mut(title).unwrap();
    clip.keyframes
        .numbers_mut()
        .upsert(StyleParameter::PositionX, seconds(0.0), 77.0)
        .unwrap();
    lay(&mut scene, Laying::Fill, AREA).unwrap();
    let style = scene
        .project
        .clip(title)
        .unwrap()
        .evaluated_style_at(seconds(1.0));
    assert_eq!(style.pos_x, 77.0, "ключи описывают свой путь");

    let mut scene = Scene::tilting();
    assert!(lay(&mut scene, Laying::Fill, AREA).is_err(), "не привязан");
}
