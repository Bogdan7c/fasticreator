//! Привязанное к предмету доходит до движка каждым кадром, даже если своих ключей у него нет.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::model::{
    mask::{MaskOwner, MaskParameter, MaskShape, MaskTemplate},
    project::{Follower, MaskEdit, TrackingEdit},
    tracking::{
        Corners, MotionPath,
        scene::{OUTLINE, Scene, WIDTH, object_spec, path, pose, tilted_corners},
    },
};
use crate::test_support::DirectEdits;
use projection::{Projection, Quad};

fn timeline(project: &Project) -> Timeline {
    let plan = PlaybackPlan::snapshot(project).unwrap();
    build_timeline(
        &plan,
        &HashSet::new(),
        &SoundAutomation::default(),
        &shelf(),
        &EffectPermits::default(),
    )
}

#[test]
fn a_followed_title_moves_in_the_engine() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |follow| follow.size = true);
    let timeline = timeline(&scene.project);
    // Титр лежит на верхней дорожке, а верхняя рисуется последней.
    let title = &timeline.visual_tracks.last().unwrap().clips[0];
    for at in [0.0, 1.5, 8.0] {
        let look = title.style.visual_at(to_media_time(seconds(at)).into());
        let known = scene.title_at(at);
        assert!((look.offset_x - f64::from(known.pos_x)).abs() < 1e-3);
        assert!((look.scale_x - f64::from(pose(at).scale)).abs() < 1e-4);
    }
    let hidden = title.style.visual_at(to_media_time(seconds(4.5)).into());
    assert_eq!(hidden.opacity, 0.0);
}

#[test]
fn a_title_on_a_surface_reaches_the_engine_with_its_tilt() {
    let mut scene = Scene::tilting();
    scene.follow_from(0.0, |follow| follow.surface = true);
    let timeline = timeline(&scene.project);
    let title = &timeline.visual_tracks.last().unwrap().clips[0];
    let look = title.style.visual_at(to_media_time(seconds(7.0)).into());
    // То, что закрывало рамку в первом кадре, закрывает её и теперь, когда предмет отвернулся.
    let on_frame = |corners: Corners| Quad::from(corners.map(|corner| corner.times(WIDTH)));
    let shown = look.laid.apply_quad(&on_frame(OUTLINE.corners())).unwrap();
    let known = on_frame(tilted_corners(7.0));
    for (shown, known) in shown.0.iter().zip(known.0) {
        let miss = (shown[0] - known[0]).hypot(shown[1] - known[1]);
        assert!(miss < 0.05, "{shown:?} {known:?}");
    }
    let still = &timeline.visual_tracks[0].clips[0];
    let still = still.style.visual_at(to_media_time(seconds(7.0)).into());
    assert_eq!(still.laid, Projection::STILL);
}

#[test]
fn a_followed_mask_moves_in_the_engine() {
    let mut scene = Scene::new();
    let owner = MaskOwner::Clip;
    let template = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
    let add = MaskEdit::Add { owner, template };
    scene.project.edit_clip_mask(scene.clip, add).unwrap();
    let mask = scene.project.clip(scene.clip).unwrap().masks().masks()[0].id();
    let clip = scene.clip;
    let edit = TrackingEdit::Add {
        object: Box::new(object_spec(scene.media)),
        attach: Some(Follower::Mask { clip, mask }),
        at: seconds(0.0),
        lay: None,
        when_hidden: crate::model::tracking::WhenHidden::default(),
    };
    scene.project.edit_tracking(edit).unwrap();
    let timeline = timeline(&scene.project);
    let masks = &timeline.visual_tracks[0].clips[0].masks;
    let clip = scene.project.clip(clip).unwrap();
    let sights = scene.project.sights_of(clip.id(), &Knowledge::default());
    let known = |at: f64| {
        let look = clip.shown_mask_at(clip.mask(mask).unwrap(), seconds(at), &sights);
        f64::from(look.values.get(MaskParameter::PositionX))
    };
    assert!((known(8.0) - known(0.0)).abs() > 300.0);
    for at in [0.0, 1.5, 8.0] {
        let shown = masks.at(to_media_time(seconds(at)))[0].center[0];
        assert!((shown - known(at)).abs() < 1e-2);
    }
    // Предмет скрылся: гаснет фигура маски, а её сила остаётся прежней. Иначе правка с такой
    // маской накрыла бы весь кадр.
    let hidden = &masks.at(to_media_time(seconds(4.5)))[0];
    assert_eq!((hidden.presence, hidden.opacity), (0.0, 1.0));
}

#[test]
fn tracking_again_changes_what_is_played() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let before = PlaybackPlan::snapshot(&scene.project).unwrap();
    let mut points = path().points().to_vec();
    points[10].pose.place.x += 0.1;
    let retrack = TrackingEdit::Mend {
        object: scene.object,
        path: MotionPath::new(points).unwrap(),
        checked: None,
    };
    let same = PlaybackPlan::snapshot(&scene.project).unwrap();
    assert!(before.montage().has_same_playback_as(same.montage()));
    scene.project.edit_tracking(retrack).unwrap();
    let after = PlaybackPlan::snapshot(&scene.project).unwrap();
    assert!(!before.montage().has_same_playback_as(after.montage()));
}
