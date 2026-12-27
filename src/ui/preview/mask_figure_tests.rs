//! Ручки маски: где стоят, как берутся и что меняют — при повёрнутом и растянутом клипе.
use super::*;
use crate::model::{
    clip_style::ClipStyle,
    mask::{Contour, MaskAnchor, MaskSettings, MaskValues},
    settings::FrameSize,
};
use crate::test_support::DirectIds;

/// Кадр 1920×1080, показанный вдвое мельче.
fn viewport() -> ViewportTransform {
    let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(960.0, 540.0));
    ViewportTransform::new(rect, FrameSize::new(1920, 1080).unwrap())
}

fn look(shape: MaskShape) -> MaskLook {
    let corner = |x, y| ContourPoint::corner(MaskVector::new(x, y));
    let square = [
        corner(-200.0, -200.0),
        corner(200.0, -200.0),
        corner(200.0, 200.0),
        corner(-200.0, 200.0),
    ];
    MaskLook {
        shape,
        settings: MaskSettings::default(),
        values: MaskValues::default()
            .with(MaskParameter::PositionX, 100.0)
            .with(MaskParameter::Rotation, 30.0),
        contour: match shape {
            MaskShape::Contour => Contour::new(square.to_vec()).unwrap(),
            _ => Contour::default(),
        },
        object: None,
        presence: 1.0,
    }
}

/// Клип повёрнут и растянут неровно: самый трудный случай для ручек.
fn plane() -> MaskPlane {
    let mut clip = ClipStyle::default();
    clip.pos_y = 60.0;
    clip.rotation = -20.0;
    clip.set_uniform_scale(false);
    clip.set_scale_axes(80.0, 120.0);
    MaskPlane::new(MaskAnchor::Clip, &clip)
}

fn figure(look: &MaskLook) -> MaskFigure<'_> {
    MaskFigure {
        look,
        plane: plane(),
        viewport: viewport(),
        stage: Rect::from_min_size(Pos2::ZERO, egui::vec2(960.0, 540.0)),
    }
}

fn place(figure: &MaskFigure<'_>, grip: MaskGrip) -> Pos2 {
    let handles = figure.handles();
    handles.iter().find(|(own, _)| *own == grip).unwrap().1
}

/// Новый вид маски после того, как `grip` перенесли на `by` экранных точек.
fn moved(look: &MaskLook, grip: MaskGrip, by: egui::Vec2, rule: DragRule) -> MaskLook {
    let figure = figure(look);
    let from = place(&figure, grip);
    assert_eq!(
        figure.hit(from),
        Some(MaskHit::Grip(grip)),
        "ручка не берётся"
    );
    let gesture = MaskGesture {
        mask: crate::model::ids::IdAllocator::default().mask(),
        grip,
        start_pointer: figure.pointer_on_plane(from),
        start: look.clone(),
    };
    let to = figure.pointer_on_plane(from + by);
    let change = dragged(&gesture, to, rule, BendRule::Smooth);
    let mut next = look.clone();
    for (parameter, value) in change.values {
        next.values = next.values.with(parameter, value);
    }
    next.contour = change.contour.unwrap_or(next.contour);
    next
}

/// Ручка размера и точка остаются ровно под указателем.
#[test]
fn a_dragged_handle_stays_under_the_pointer() {
    let by = egui::vec2(37.0, -21.0);
    let corner = MaskGrip::Side {
        horizontal: 1,
        vertical: -1,
    };
    for (shape, grip) in [
        (MaskShape::Ellipse, corner),
        (MaskShape::Rectangle, corner),
        (MaskShape::Contour, MaskGrip::Point(2)),
    ] {
        let before = look(shape);
        let after = moved(&before, grip, by, DragRule::Free);
        let expected = place(&figure(&before), grip) + by;
        let shown = place(&figure(&after), grip);
        assert!(
            shown.distance(expected) < 0.05,
            "{shape:?}: {shown:?} {expected:?}"
        );
    }
}

#[test]
fn the_body_moves_without_changing_the_shape() {
    for shape in [MaskShape::Ellipse, MaskShape::Rectangle, MaskShape::Contour] {
        let before = look(shape);
        let figure = figure(&before);
        let middle = figure.center();
        assert_eq!(figure.hit(middle), Some(MaskHit::Grip(MaskGrip::Body)));
        assert_eq!(figure.hit(Pos2::new(2.0, 2.0)), None, "мимо фигуры");
    }
    let line = look(MaskShape::Line);
    let figure = figure(&line);
    assert_eq!(
        figure.hit(figure.center()),
        Some(MaskHit::Grip(MaskGrip::Body))
    );
}

#[test]
fn strict_drag_keeps_proportions_and_snaps_the_angle() {
    let mut before = look(MaskShape::Rectangle);
    before.values = before.values.with(MaskParameter::Height, 200.0);
    let corner = MaskGrip::Side {
        horizontal: 1,
        vertical: 1,
    };
    let after = moved(&before, corner, egui::vec2(40.0, 5.0), DragRule::Strict);
    let size = |look: &MaskLook| {
        let value = |parameter| look.values.get(parameter);
        (value(MaskParameter::Width), value(MaskParameter::Height))
    };
    assert!(size(&after).0 > 400.0);
    assert!((size(&after).0 / size(&after).1 - 2.0).abs() < 1e-3);
    let turned = moved(
        &before,
        MaskGrip::Rotate,
        egui::vec2(60.0, 10.0),
        DragRule::Strict,
    );
    let angle = turned.values.get(MaskParameter::Rotation);
    assert!(angle > 30.0 && angle % 15.0 == 0.0, "{angle}");
}

#[test]
fn softness_grows_outwards_and_never_goes_below_zero() {
    let before = look(MaskShape::Line);
    let feather = |by| {
        let after = moved(&before, MaskGrip::Feather, by, DragRule::Free);
        after.values.get(MaskParameter::Feather)
    };
    let along = place(&figure(&before), MaskGrip::Feather) - figure(&before).center();
    assert!(feather(along) > 0.0);
    assert_eq!(feather(-along * 3.0), 0.0);
}

/// Новая точка появляется под указателем и не меняет форму.
#[test]
fn a_side_offers_a_new_point_under_the_pointer() {
    let before = look(MaskShape::Contour);
    let shown = figure(&before);
    let (start, end) = (
        place(&shown, MaskGrip::Point(3)),
        place(&shown, MaskGrip::Point(0)),
    );
    let at = start.lerp(end, 0.25);
    let Some(MaskHit::NewPoint(found)) = shown.hit(at) else {
        panic!("сторона не нашлась");
    };
    assert_eq!(found.side, 3);
    assert!((found.share - 0.25).abs() < 0.01 && found.at.distance(at) < 0.1);
}

#[test]
fn a_smooth_point_stays_smooth_unless_broken() {
    let mut smooth = look(MaskShape::Contour);
    smooth.contour = toggled_corner(&smooth, 1).contour.unwrap();
    assert!(!smooth.contour.points()[1].is_corner());
    let grip = MaskGrip::Bend {
        point: 1,
        end: BendEnd::Out,
    };
    let after = moved(&smooth, grip, egui::vec2(9.0, 14.0), DragRule::Free);
    let point = after.contour.points()[1];
    assert!(point.handle_in.plus(point.handle_out).length() < 1e-3);
    assert_ne!(point.handle_out, smooth.contour.points()[1].handle_out);
    let back = toggled_corner(&after, 1).contour.unwrap();
    assert!(back.points()[1].is_corner());
    let gesture = MaskGesture {
        mask: crate::model::ids::IdAllocator::default().mask(),
        grip,
        start_pointer: MaskVector::ZERO,
        start: smooth.clone(),
    };
    let broken = dragged(&gesture, MaskVector::ZERO, DragRule::Free, BendRule::Break);
    let point = broken.contour.unwrap().points()[1];
    assert_eq!(point.handle_in, smooth.contour.points()[1].handle_in);
}
