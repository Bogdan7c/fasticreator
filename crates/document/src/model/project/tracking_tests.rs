//! Правка предметов и привязок: отказы, отмена привязки, удаление.
use super::*;
use crate::model::{
    mask::MaskVector,
    media::MediaRemovalPolicy,
    project::LinkPolicy,
    tracking::scene::{Scene, object_spec, path, seconds},
};

fn follow_edit(clip: ClipId, follow: Option<Follow>, at: f64) -> TrackingEdit {
    TrackingEdit::Follow {
        clip,
        follow,
        seen_at: seconds(at),
    }
}

#[test]
fn an_object_arrives_together_with_what_follows_it() {
    let mut scene = Scene::new();
    let attach = Some(Follower::Clip(scene.title));
    let object = Box::new(object_spec(scene.media));
    let at = seconds(3.0);
    let edit = TrackingEdit::Add {
        object,
        attach,
        at,
        lay: None,
        when_hidden: crate::model::tracking::WhenHidden::default(),
    };
    let Ok(TrackingOutcome::Added(object)) =
        scene.project.edit_tracking(edit, &Knowledge::default())
    else {
        panic!("предмет не добавлен");
    };
    let follow = *scene.project.clip(scene.title).unwrap().follow().unwrap();
    assert_eq!(follow.object, object);
    assert!(follow.position && !follow.size && !follow.rotation);
    assert_eq!(follow.when_hidden, WhenHidden::Fade);
    assert_eq!(scene.project.tracked_objects().of(scene.media).count(), 2);
}

#[test]
fn a_released_title_stays_where_it_was_seen() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |follow| follow.size = true);
    let seen = scene.title_at(7.0);
    let edit = follow_edit(scene.title, None, 7.0);
    scene
        .project
        .edit_tracking(edit.clone(), &Knowledge::default())
        .unwrap();
    for at in [1.0, 7.0] {
        let shown = scene.title_at(at);
        assert!((shown.pos_x - seen.pos_x).abs() < 1e-2);
        assert!((shown.scale_x() - seen.scale_x()).abs() < 1e-2);
        assert_eq!(shown.opacity, 100.0);
    }
    let again = scene.project.edit_tracking(edit, &Knowledge::default());
    assert_eq!(again, Ok(TrackingOutcome::Edited(EditOutcome::Unchanged)));
}

#[test]
fn impossible_links_are_refused() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let follow = *scene.project.clip(scene.title).unwrap().follow().unwrap();
    // За предметом на самом себе едет стабилизация, а не привязка.
    let itself = follow_edit(scene.clip, Some(follow), 0.0);
    assert_eq!(
        scene.project.edit_tracking(itself, &Knowledge::default()),
        Err(ClipOpError::FollowRejected)
    );
    let unknown = Follow {
        object: ObjectId::from_value(999),
        ..follow
    };
    let unknown = follow_edit(scene.title, Some(unknown), 0.0);
    assert_eq!(
        scene.project.edit_tracking(unknown, &Knowledge::default()),
        Err(ClipOpError::ObjectNotFound)
    );
    let mut broken = object_spec(scene.media);
    broken.outline.size = MaskVector::ZERO;
    let broken = TrackingEdit::Add {
        object: Box::new(broken),
        attach: None,
        at: Time::ZERO,
        lay: None,
        when_hidden: crate::model::tracking::WhenHidden::default(),
    };
    assert_eq!(
        scene.project.edit_tracking(broken, &Knowledge::default()),
        Err(ClipOpError::FollowRejected)
    );
}

#[test]
fn removing_the_object_or_its_file_releases_everyone() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let mut other = scene.project.clone();
    let object = scene.object;
    scene
        .project
        .edit_tracking(TrackingEdit::Remove { object }, &Knowledge::default())
        .unwrap();
    assert!(scene.project.clip(scene.title).unwrap().follow().is_none());
    assert_eq!(scene.project.tracked_objects().iter().count(), 0);
    let policy = MediaRemovalPolicy::RefuseWhenInUse;
    other
        .delete_clips(
            &[scene.clip],
            super::super::GapPolicy::Keep,
            LinkPolicy::IgnoreLinks,
            &Knowledge::default(),
        )
        .unwrap();
    other.remove_media_source(scene.media, policy).unwrap();
    assert!(other.clip(scene.title).unwrap().follow().is_none());
    assert_eq!(other.tracked_objects().iter().count(), 0);
}

#[test]
fn tracking_again_keeps_the_links_and_the_name() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let object = scene.object;
    let points = path().points()[..300].to_vec();
    let retrack = TrackingEdit::Mend {
        object,
        path: MotionPath::new(points).unwrap(),
        checked: None,
    };
    scene
        .project
        .edit_tracking(retrack, &Knowledge::default())
        .unwrap();
    let name = "Red car".to_owned();
    scene
        .project
        .edit_tracking(TrackingEdit::Rename { object, name }, &Knowledge::default())
        .unwrap();
    let known = scene.project.tracked_objects().get(object).unwrap();
    assert_eq!(
        (known.name(), known.path().points().len()),
        ("Red car", 300)
    );
    assert!(scene.project.clip(scene.title).unwrap().follow().is_some());
}

#[test]
fn moving_to_another_object_does_not_throw_the_title_aside() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let seen = scene.title_at(7.0);
    let edit = TrackingEdit::Add {
        object: Box::new(object_spec(scene.media)),
        attach: Some(Follower::Clip(scene.title)),
        at: seconds(7.0),
        lay: None,
        when_hidden: crate::model::tracking::WhenHidden::default(),
    };
    scene
        .project
        .edit_tracking(edit, &Knowledge::default())
        .unwrap();
    let shown = scene.title_at(7.0);
    assert!((shown.pos_x - seen.pos_x).abs() < 0.1, "{}", shown.pos_x);
    assert!((shown.pos_y - seen.pos_y).abs() < 0.1);
}
