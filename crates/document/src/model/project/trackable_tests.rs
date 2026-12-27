use super::super::{GapPolicy, LinkPolicy, TrackState};
use super::*;
use crate::model::tracking::scene::{Scene, WIDTH, seconds};

const BOX: DrawnBox = DrawnBox {
    center: MaskVector::new(192.0, -96.0),
    size: MaskVector::new(384.0, 192.0),
};

#[test]
fn a_box_on_the_screen_finds_the_picture_under_it() {
    let mut scene = Scene::new();
    let title = TrackFor::Follower(Follower::Clip(scene.title));
    let clip = scene.project.editable_clip_mut(scene.clip).unwrap();
    clip.style.pos_x = 96.0;
    clip.style.set_scale_axes(200.0, 200.0);
    let place = scene
        .project
        .track_place(title, seconds(3.0), BOX, &Knowledge::default())
        .unwrap();
    assert_eq!((place.clip, place.source), (scene.clip, scene.media));
    assert_eq!(place.drawn_at, seconds(3.0));
    let known = MaskVector::new(48.0 / WIDTH, -48.0 / WIDTH);
    assert!(place.outline.center.minus(known).length() < 1e-5);
    assert!((place.outline.size.x - 0.1).abs() < 1e-5);
    // Обратный путь приводит в те же углы.
    let object = scene.project.tracked_objects().get(scene.object).unwrap();
    let pose = Pose {
        place: place.outline.center,
        ..object.path().points()[0].pose
    };
    let still = MotionPath::new(vec![crate::model::tracking::PathPoint {
        from: seconds(0.0),
        pose,
        surface: place.outline.corners_at(&pose),
        is_surface_sure: true,
        trust: Trust::Sure,
    }]);
    let project = &scene.project;
    let shown = project.object_on_clip(
        scene.clip,
        &still.unwrap(),
        &place.outline,
        &Knowledge::default(),
    );
    let shown = shown.unwrap();
    let corner = shown.corners_of(&shown.pose_at(seconds(3.0)))[0];
    let known = BOX.center.minus(BOX.size.times(0.5));
    assert!(corner.minus(known).length() < 0.05, "{corner:?}");
}

#[test]
fn nothing_is_tracked_beside_the_picture_or_on_a_hidden_track() {
    let mut scene = Scene::new();
    let subject = TrackFor::Clip(scene.clip);
    let aside = DrawnBox {
        center: MaskVector::new(0.0, 700.0),
        ..BOX
    };
    let project = &mut scene.project;
    assert!(
        project
            .track_place(subject, seconds(3.0), aside, &Knowledge::default())
            .is_none()
    );
    assert!(
        project
            .track_place(subject, seconds(12.0), BOX, &Knowledge::default())
            .is_none()
    );
    // Титр не картинка: на нём искать нечего.
    let title = TrackFor::Clip(scene.title);
    assert!(
        project
            .track_place(title, seconds(3.0), BOX, &Knowledge::default())
            .is_none()
    );
    let under = TrackFor::Follower(Follower::Clip(scene.title));
    assert_eq!(project.objects_near(Follower::Clip(scene.title)).len(), 1);
    project
        .set_track_state(scene.video, TrackState::Visibility(false))
        .unwrap();
    assert!(
        project
            .track_place(under, seconds(3.0), BOX, &Knowledge::default())
            .is_none()
    );
}

#[test]
fn a_title_needs_only_what_is_under_it() {
    let mut scene = Scene::new();
    let links = LinkPolicy::IgnoreLinks;
    let project = &mut scene.project;
    // Из ролика вырезали середину: титру нужны оба оставшихся куска.
    let right = project.split_clips(&[scene.clip], seconds(4.0), links);
    let right = right.unwrap()[0];
    let last = project.split_clips(&[right], seconds(6.0), links).unwrap();
    project
        .delete_clips(&[right], GapPolicy::Keep, links, &Knowledge::default())
        .unwrap();
    let title = project.editable_clip_mut(scene.title).unwrap();
    title.timeline = crate::model::time::TimeRange::new(seconds(1.0), seconds(9.0)).unwrap();
    let title = TrackFor::Follower(Follower::Clip(scene.title));
    let place = project
        .track_place(title, seconds(7.0), BOX, &Knowledge::default())
        .unwrap();
    assert_eq!(place.clip, last[0]);
    assert_eq!(
        (place.span.start(), place.span.end()),
        (seconds(1.0), seconds(9.0))
    );
    // Предмету самого клипа нужен весь клип, и только он.
    let own = project.track_place(
        TrackFor::Clip(last[0]),
        seconds(7.0),
        BOX,
        &Knowledge::default(),
    );
    let span = own.unwrap().span;
    assert_eq!((span.start(), span.end()), (seconds(6.0), seconds(10.0)));
}

/// Вертикальный кадр едет за предметом: предмет виден, а картинка закрывает весь кадр.
#[test]
fn a_vertical_frame_keeps_the_object_in_sight() {
    use crate::model::project::{FrameEdit, HandCare};
    let scene = Scene::new();
    let mut project = scene.project;
    let size = crate::model::settings::FrameAspectPreset::Portrait.frame_size();
    let name = String::new();
    project.edit_formats(FrameEdit::Add { size, name }).unwrap();
    let format = project.formats().iter().next().map(|format| format.id());
    project.wear_format(format);
    let shown = project.seen(&Knowledge::default()).unwrap();
    let names = shown.objects_to_keep(scene.clip);
    assert_eq!(names.len(), 1);
    let take = shown
        .take_keeping(scene.clip, scene.object, 0.01, &Knowledge::default())
        .unwrap();
    let care = HandCare {
        smoothing: Time::ZERO,
        looseness: 0.01,
    };
    let takes = vec![take];
    project
        .edit_shown(
            |project| project.record_clip_knobs(scene.clip, &takes, care),
            |_| true,
            &Knowledge::default(),
        )
        .unwrap();
    // Основной кадр стоит, как стоял.
    assert!(!project.clip(scene.clip).unwrap().keyframes().is_animated());
    let shown = project.seen(&Knowledge::default()).unwrap();
    let object = shown.tracked_objects().get(scene.object).unwrap();
    let on_clip = shown.object_on_clip(
        scene.clip,
        object.path(),
        object.outline(),
        &Knowledge::default(),
    );
    let on_clip = on_clip.unwrap();
    for tenth in 0..99 {
        let at = Time::try_from_secs_f64(f64::from(tenth) / 10.0).unwrap();
        let area =
            crate::model::ruler::area_on_frame(&shown, &[scene.clip], at, &Knowledge::default())
                .unwrap();
        let (left, right) = (
            area.center.x - area.size.x / 2.0,
            area.center.x + area.size.x / 2.0,
        );
        assert!(left <= -539.0 && right >= 539.0, "{tenth}: {area:?}");
        let place = on_clip.pose_at(at).place.x;
        let is_by_the_edge = left > -565.0 || right < 565.0;
        assert!(place.abs() < 45.0 || is_by_the_edge, "{tenth}: {place}");
    }
}

/// Подпись, которая едет за предметом, и стрелка к нему держатся за него и в вертикальном кадре. Правка в
/// нём связей основного кадра не трогает.
#[test]
fn followers_stay_with_their_object_in_another_frame() {
    use crate::model::{project::FrameEdit, shape::LineEnd};
    let mut scene = Scene::new();
    scene.follow_from(2.0, |_| {});
    let arrow = scene.add_arrow();
    scene.hold_end(arrow, LineEnd::Finish, 2.0);
    let (title, clip, object) = (scene.title, scene.clip, scene.object);
    let mut project = scene.project;
    let at = Time::try_from_secs_f64(5.0).unwrap();
    // Где подпись и конец стрелки стоят от предмета, в его собственном масштабе.
    let apart = |project: &Project| {
        let known = project.tracked_objects().get(object).unwrap();
        let on_clip =
            project.object_on_clip(clip, known.path(), known.outline(), &Knowledge::default());
        let object = on_clip.unwrap().pose_at(at).place;
        let shown = |id| {
            let sights = project.sights_of(id, &Knowledge::default());
            (
                project.clip(id).unwrap().shown_style_at(at, &sights),
                sights,
            )
        };
        let line = project.clip(arrow).unwrap();
        let (style, sights) = shown(arrow);
        let held = line.held_ends_at(at, &sights).shifts.ends[1];
        let end = line
            .shape()
            .unwrap()
            .end_at(LineEnd::Finish, line.local_time(at));
        [
            shown(title).0.middle().minus(object),
            style.on_frame(end.plus(held)).minus(object),
        ]
    };
    let was = apart(&project);
    // И в таком же кадре, и в подробном: отступ растёт ровно как предмет.
    for (width, height) in [(1080, 1920), (2160, 3840)] {
        let size = crate::model::settings::FrameSize::new(width, height).unwrap();
        let name = String::new();
        project.edit_formats(FrameEdit::Add { size, name }).unwrap();
        let format = project.formats().iter().last().map(|format| format.id());
        project.wear_format(format);
        let shown = project.seen(&Knowledge::default()).unwrap();
        let growth = shown.clip(clip).unwrap().style().scale / 100.0;
        for (was, now) in was.into_iter().zip(apart(&shown)) {
            let away = was.times(growth).minus(now).length();
            assert!(away < 1.0, "{width}: {was:?} {now:?}");
        }
    }
    let before = project.clone();
    let split = |project: &mut Project| {
        project.set_clips_enabled(
            &[title],
            false,
            crate::model::project::LinkPolicy::IgnoreLinks,
        )
    };
    project
        .edit_shown(split, |_| true, &Knowledge::default())
        .unwrap();
    let ties = |project: &Project| {
        let line = project.clip(arrow).unwrap().shape().unwrap();
        (project.clip(title).unwrap().follow().copied(), *line.ties())
    };
    assert_eq!(ties(&project), ties(&before));
}
