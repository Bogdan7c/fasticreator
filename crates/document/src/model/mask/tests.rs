//! Форма контура во времени и смена привязки.
use super::*;
use crate::model::keyframe::{Curve, CurveHandle, Easing, Retime, TimeShift};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Треугольник, у которого по номеру видно, какая это поза.
fn triangle(size: f32) -> Contour {
    let corner = |x, y| ContourPoint::corner(MaskVector::new(x * size, y * size));
    Contour::new(vec![corner(-1.0, 1.0), corner(1.0, 1.0), corner(0.0, -1.0)]).unwrap()
}

fn mask() -> Mask {
    let template = MaskTemplate {
        contour: triangle(10.0),
        ..MaskTemplate::centered(MaskShape::Contour, (1920.0, 1080.0))
    };
    Mask::new(MaskId::from_value(1), template)
}

fn size(mask: &Mask, at: f64) -> f32 {
    mask.contour_at(secs(at)).points()[1].position.x
}

fn animated(poses: &[(f64, f32)]) -> Mask {
    let mut mask = mask();
    for (at, size) in poses {
        mask.set_contour(Some(secs(*at)), triangle(*size)).unwrap();
    }
    mask
}

/// Позы и ключи всегда соответствуют друг другу.
fn check(mask: &Mask) {
    let track = mask.keyframes().track(MaskParameter::Path);
    let numbers: Vec<_> = track.map_or(vec![], |track| {
        track.keys().iter().map(|key| key.value).collect()
    });
    let expected: Vec<_> = (0..mask.poses().len()).map(|index| index as f32).collect();
    assert_eq!(numbers, expected);
}

#[test]
fn the_shape_flows_between_its_poses_in_any_order_of_editing() {
    let mask = animated(&[(4.0, 50.0), (0.0, 10.0), (2.0, 30.0)]);
    check(&mask);
    let shown = [0.0, 1.0, 2.0, 3.0, 4.0, 9.0].map(|at| size(&mask, at));
    assert_eq!(shown, [10.0, 20.0, 30.0, 40.0, 50.0, 50.0]);
}

#[test]
fn moving_and_removing_keys_carries_the_poses_along() {
    let mut mask = animated(&[(0.0, 10.0), (2.0, 30.0), (4.0, 50.0)]);
    let path = MaskParameter::Path;
    mask.change_track(path, |track| {
        track.shift_keys(&[secs(0.0)], TimeShift::between(secs(0.0), secs(6.0)))
    })
    .unwrap();
    check(&mask);
    assert_eq!((size(&mask, 2.0), size(&mask, 6.0)), (30.0, 10.0));
    mask.change_track(path, |track| track.remove(secs(4.0)).map(|_| ()))
        .unwrap();
    check(&mask);
    assert_eq!(size(&mask, 4.0), 20.0);
    // Ключ без новой формы запоминает ту, что видна.
    mask.upsert_key(path, secs(3.0), 0.0).unwrap();
    check(&mask);
    assert_eq!(size(&mask, 3.0), 25.0);
}

/// Кривая с проскоком проходит дальше своей позы, но не притягивается к чужой.
#[test]
fn an_overshooting_curve_continues_its_own_motion() {
    let mut mask = animated(&[(0.0, 10.0), (2.0, 30.0), (4.0, 1000.0)]);
    let easing = Easing::Curve(Curve {
        start: CurveHandle::new(0.2, 1.5).unwrap(),
        finish: CurveHandle::new(0.8, 1.5).unwrap(),
    });
    mask.change_track(MaskParameter::Path, |track| {
        track.set_easing(secs(0.0), easing)
    })
    .unwrap();
    let past = size(&mask, 1.4);
    assert!((30.0..45.0).contains(&past), "{past}");
}

#[test]
fn a_cut_piece_keeps_the_motion_of_the_shape() {
    let whole = animated(&[(0.0, 10.0), (2.0, 30.0), (4.0, 10.0)]);
    let mut piece = whole.clone();
    piece.keep_animation(secs(1.0), secs(3.0));
    check(&piece);
    for step in 0..=8 {
        let at = f64::from(step) / 4.0;
        let gap = size(&piece, at) - size(&whole, at + 1.0);
        assert!(gap.abs() < 0.01, "{at}: {gap}");
    }
    let mut stretched = whole;
    stretched.retime_animation(&Retime::all(&|at| Time::from_ticks(at.ticks() * 2)));
    check(&stretched);
    assert_eq!(size(&stretched, 4.0), 30.0);
}

/// Точка добавляется и в позах: иначе форма между ключами рассыпалась бы.
#[test]
fn a_new_point_appears_in_every_pose() {
    let mut mask = animated(&[(0.0, 10.0), (2.0, 30.0)]);
    let insert = ContourEdit::Insert {
        side: 0,
        share: 0.5,
    };
    assert!(mask.edit_contour(insert));
    assert!(mask.poses().iter().all(|pose| pose.points().len() == 4));
    assert_eq!(mask.contour_at(secs(1.0)).points().len(), 4);
    assert!(mask.edit_contour(ContourEdit::Remove { index: 1 }));
    // Из треугольника точку уже не убрать, и маска при отказе не меняется.
    let before = mask.clone();
    assert!(!mask.edit_contour(ContourEdit::Remove { index: 0 }));
    assert_eq!(mask, before);
    let wrong = mask.set_contour(None, triangle(5.0).with_point(0, 0.5).unwrap());
    assert!(wrong.is_err());
}

#[test]
fn stopping_the_animation_leaves_the_visible_shape() {
    let mut frozen = animated(&[(0.0, 10.0), (2.0, 30.0)]);
    let mut stopped = frozen.clone();
    frozen.freeze_at(secs(1.0));
    check(&frozen);
    assert_eq!(size(&frozen, 0.0), 20.0);
    let path = MaskParameter::Path;
    let value = stopped.value_at(path, secs(1.0)).unwrap();
    stopped
        .change_track(path, |track| {
            *track = KeyframeTrack::default();
            Ok(())
        })
        .unwrap();
    stopped.set_constant(path, value);
    check(&stopped);
    assert_eq!(size(&stopped, 0.0), 20.0);
}

#[test]
fn a_mask_stays_where_it_was_when_it_is_glued_to_something_else() {
    let mut clip = ClipStyle {
        pos_x: 300.0,
        pos_y: -120.0,
        rotation: 90.0,
        ..ClipStyle::default()
    };
    clip.set_scale_axes(200.0, 200.0);
    let mut mask = Mask::new(
        MaskId::from_value(1),
        MaskTemplate::centered(MaskShape::Rectangle, (400.0, 200.0)),
    );
    mask.set_constant(MaskParameter::PositionX, 50.0);
    let before = *mask.values();
    let to = |anchor| MaskSettings {
        anchor,
        ..MaskSettings::default()
    };
    mask.set_settings(to(MaskAnchor::Frame), &clip);
    let value = |mask: &Mask, parameter| mask.values().get(parameter);
    // 50 вправо по клипу — это 100 вниз по кадру от середины клипа.
    assert!((value(&mask, MaskParameter::PositionX) - 300.0).abs() < 0.01);
    assert!((value(&mask, MaskParameter::PositionY) + 20.0).abs() < 0.01);
    assert!((value(&mask, MaskParameter::Width) - 400.0).abs() < 0.01);
    assert!((value(&mask, MaskParameter::Rotation) - 90.0).abs() < 0.01);
    mask.set_settings(to(MaskAnchor::Clip), &clip);
    for parameter in MaskParameter::ALL {
        let gap = value(&mask, parameter) - before.get(parameter);
        assert!(gap.abs() < 0.01, "{parameter:?}: {gap}");
    }
}

/// Путь по экрану не меняется, какие бы ручки ни были анимированы.
#[test]
fn an_animated_mask_keeps_its_way_when_it_is_glued_to_something_else() {
    use MaskParameter::{Feather, PositionX, PositionY, Rotation};
    let mut clip = ClipStyle {
        pos_x: 300.0,
        pos_y: -120.0,
        rotation: 30.0,
        ..ClipStyle::default()
    };
    clip.set_scale_axes(200.0, 200.0);
    let secs = |value: f64| Time::from_ticks((value * 35_280_000.0) as i64);
    let animated: [&[(MaskParameter, f64, f32)]; 4] = [
        &[(Feather, 1.0, 40.0)],
        &[(PositionX, 0.0, -100.0), (PositionX, 2.0, 100.0)],
        &[
            (PositionX, 0.0, -100.0),
            (PositionX, 2.0, 100.0),
            (PositionY, 1.0, 50.0),
            (PositionY, 3.0, -50.0),
        ],
        &[(Rotation, 0.0, 0.0), (Rotation, 2.0, 90.0)],
    ];
    for keys in animated {
        let mut mask = Mask::new(
            MaskId::from_value(1),
            MaskTemplate::centered(MaskShape::Rectangle, (400.0, 200.0)),
        );
        for (parameter, at, value) in keys {
            mask.upsert_key(*parameter, secs(*at), *value).unwrap();
        }
        let moments = [0.0, 0.5, 1.0, 1.7, 2.5, 4.0].map(secs);
        let before = moments.map(|at| mask.look_at(at).values);
        let to = |anchor| MaskSettings {
            anchor,
            ..MaskSettings::default()
        };
        mask.set_settings(to(MaskAnchor::Frame), &clip);
        let plane = MaskPlane::new(MaskAnchor::Clip, &clip);
        for (at, was) in moments.iter().zip(&before) {
            let now = mask.look_at(*at).values;
            let place =
                |values: &MaskValues| MaskVector::new(values.get(PositionX), values.get(PositionY));
            let gap = place(&now).minus(plane.to_frame(place(was))).length();
            assert!(gap < 0.05, "{keys:?} в {at:?}: сдвиг {gap}");
            assert!((now.get(Rotation) - was.get(Rotation) - 30.0).abs() < 0.01);
            assert!((now.get(Feather) - was.get(Feather) * 2.0).abs() < 0.01);
        }
        mask.set_settings(to(MaskAnchor::Clip), &clip);
        for (at, was) in moments.iter().zip(&before) {
            let now = mask.look_at(*at).values;
            for parameter in MaskParameter::ALL {
                let gap = now.get(parameter) - was.get(parameter);
                assert!(gap.abs() < 0.05, "{parameter:?} в {at:?}: {gap}");
            }
        }
    }
}

#[test]
fn a_shape_has_only_its_own_parameters() {
    let mut circle = Mask::new(
        MaskId::from_value(1),
        MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0)),
    );
    assert_eq!(circle.value_at(MaskParameter::Roundness, Time::ZERO), None);
    let refused = circle.upsert_key(MaskParameter::Path, Time::ZERO, 0.0);
    assert_eq!(refused, Err(KeyframeError::ParameterNotAnimated));
}
