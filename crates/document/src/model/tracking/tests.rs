use super::{scene::*, *};
use crate::model::{clip_style::ClipStyle, mask::MaskLook};

const PLAIN: WhenHidden = WhenHidden::Continue;

fn near(found: Pose, known: Pose, tolerance: f32) {
    let miss = found.place.minus(known.place).length();
    let turned = (found.rotation - known.rotation).abs();
    let grown = (found.scale - known.scale).abs();
    let is_near = miss < tolerance && turned < tolerance * 100.0 && grown < tolerance * 5.0;
    assert!(is_near, "{found:?}, ждали {known:?}");
}

#[test]
fn path_answers_for_the_frame_on_the_screen() {
    let path = path();
    let at = |at: f64| path.shown_pose(seconds(at), 0.0, PLAIN);
    near(at(1.0), pose(1.0), 1e-5);
    // Между кадрами на экране всё ещё прежний кадр.
    near(at(1.02), pose(1.0), 1e-5);
    // За концом пути остаётся последнее известное место.
    near(at(100.0), pose(599.0 / 30.0), 1e-5);
}

#[test]
fn hidden_stretch_is_known_and_waited_out_or_crossed() {
    let path = path();
    let shown = |at: f64, hidden| path.shown_pose(seconds(at), 0.0, hidden);
    // Через пропажу идём прямо к месту, где предмет появился снова.
    near(shown(4.5, WhenHidden::Continue), pose(4.5), 2e-3);
    near(shown(4.9, WhenHidden::Wait), pose(4.0 - 1.0 / 30.0), 1e-5);
    let absences: Vec<_> = path.absences().collect();
    let hidden = Absence {
        from: seconds(HIDDEN.start),
        until: Some(seconds(HIDDEN.end)),
    };
    assert_eq!(absences, [hidden]);
}

#[test]
fn a_blink_of_the_tracker_hides_nothing() {
    let mut points = path().points().to_vec();
    for point in &mut points[30..33] {
        point.trust = Trust::Hidden;
        point.pose = pose(9.0);
    }
    let path = MotionPath::new(points).unwrap();
    assert_eq!(path.absences().count(), 1, "только настоящая пропажа");
    let shown = path.shown_pose(seconds(1.05), 0.0, WhenHidden::Fade);
    near(shown, pose(1.0 + 1.0 / 30.0), 1e-4);
}

#[test]
fn smoothing_calms_the_shake_without_lagging_behind() {
    let mut points = path().points().to_vec();
    for (index, point) in points.iter_mut().enumerate() {
        let shake = if index % 2 == 0 { 0.002 } else { -0.002 };
        point.pose.place.x += shake;
    }
    let path = MotionPath::new(points).unwrap();
    let miss = |smoothing| {
        let found = path.shown_pose(seconds(2.0), smoothing, PLAIN);
        (found.place.x - pose(2.0).place.x).abs()
    };
    assert!(miss(0.0) > 0.0019);
    assert!(miss(20.0) < 0.0002, "{}", miss(20.0));
}

#[test]
fn a_full_turn_does_not_jump_back() {
    let points = (0..40).map(|frame| {
        // Трекер отдаёт угол от -180 до 180.
        let turned = (frame * 20 + 180) % 360 - 180;
        PathPoint {
            from: seconds(f64::from(frame) / 30.0),
            pose: Pose {
                rotation: turned as f32,
                ..pose(0.0)
            },
            surface: OUTLINE.corners(),
            is_surface_sure: true,
            trust: Trust::Sure,
        }
    });
    let path = MotionPath::new(points.collect()).unwrap();
    let turned: Vec<_> = path
        .points()
        .iter()
        .map(|point| point.pose.rotation)
        .collect();
    assert!(
        turned
            .windows(2)
            .all(|pair| (pair[1] - pair[0] - 20.0).abs() < 1e-3)
    );
}

#[test]
fn broken_paths_are_refused() {
    let points = path().points().to_vec();
    assert!(MotionPath::new(Vec::new()).is_none());
    let mut shuffled = points.clone();
    shuffled.swap(3, 4);
    assert!(MotionPath::new(shuffled).is_none());
    let mut broken = points;
    broken[7].pose.scale = f32::NAN;
    assert!(MotionPath::new(broken).is_none());
}

#[test]
fn beyond_the_watched_part_nothing_is_claimed() {
    let path = path();
    let trust = |at: f64| path.trust_at(seconds(at));
    assert_eq!(trust(1.0), Some(Trust::Sure));
    assert_eq!(trust(4.5), Some(Trust::Hidden));
    assert_eq!(trust(19.99), Some(Trust::Sure));
    assert_eq!(trust(20.1), None);
    let points = path.points()[60..].to_vec();
    let late = MotionPath::new(points).unwrap();
    assert_eq!(late.trust_at(seconds(1.0)), None);
}

fn follow(change: impl FnOnce(&mut Follow)) -> Carry {
    let home = OUTLINE.corners_at(&pose(1.0));
    let mut follow = Follow::covering(ObjectId::from_value(1), pose(1.0), home);
    change(&mut follow);
    follow.carry(&Sight {
        pose: pose(6.0),
        surface: SurfaceSight {
            outline: OUTLINE.corners(),
            main: None,
            fitted: None,
            shown: OUTLINE.corners_at(&pose(6.0)),
        },
        moment: Time::ZERO,
        presence: 0.5,
    })
}

#[test]
fn knobs_come_back_from_the_screen_unchanged() {
    let own = ClipStyle {
        pos_x: 120.0,
        pos_y: -40.0,
        rotation: 12.0,
        ..ClipStyle::default()
    };
    let nothing = |_: &mut Follow| {};
    let only_place = |follow: &mut Follow| (follow.size, follow.rotation) = (false, false);
    let only_look = |follow: &mut Follow| follow.position = false;
    for carry in [follow(nothing), follow(only_place), follow(only_look)] {
        let shown = carry.show_style(&own);
        assert_ne!(shown, own);
        assert_eq!(shown.opacity, own.opacity * 0.5);
        let back = carry.knobs_for_style(&shown);
        let miss = (back.pos_x - own.pos_x).hypot(back.pos_y - own.pos_y);
        assert!(miss < 1e-2, "{back:?}");
        assert!((back.rotation - own.rotation).abs() < 1e-3);
        assert!((back.scale - own.scale).abs() < 1e-3);
    }
}

#[test]
fn a_mask_grows_and_turns_with_the_object() {
    use crate::model::mask::{Contour, MaskParameter, MaskSettings, MaskShape, MaskValues};
    let look = MaskLook {
        shape: MaskShape::Ellipse,
        settings: MaskSettings::default(),
        values: MaskValues::default()
            .with(MaskParameter::Width, 100.0)
            .with(MaskParameter::Feather, 10.0),
        contour: Contour::default(),
        object: None,
        presence: 1.0,
    };
    let carry = follow(|_| {});
    let shown = carry.show_mask(look.clone());
    assert_eq!(shown.presence, 0.5, "предмет наполовину скрылся");
    let shown = shown.values;
    let growth = 1.6 / 1.1;
    let near = |parameter, known: f32| (shown.get(parameter) - known).abs() < 1e-2;
    assert!(near(MaskParameter::Width, 100.0 * growth));
    assert!(near(MaskParameter::Feather, 10.0 * growth));
    assert!(near(MaskParameter::Rotation, 15.0));
    assert!(near(MaskParameter::Opacity, 100.0));
    let back = carry.knobs_for_mask(&shown);
    assert!((back.get(MaskParameter::Width) - 100.0).abs() < 1e-2);
}
