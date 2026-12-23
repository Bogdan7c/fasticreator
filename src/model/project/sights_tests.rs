//! Титры и маски едут за предметом, что бы ни делали с клипом, где он виден.
use super::super::{Follower, LinkPolicy, MaskEdit};
use super::*;
use crate::model::{
    mask::{MaskOwner, MaskParameter, MaskShape, MaskTemplate, MaskVector},
    project::GapPolicy,
    tracking::scene::{Scene, WIDTH, pose, seconds},
};

/// Где должен стоять титр, который в момент `from` стоял посреди кадра.
fn beside(from: f64, now: f64) -> MaskVector {
    let (home, to) = (pose(from), pose(now));
    let away = MaskVector::ZERO.minus(home.place.times(WIDTH));
    let grown = away.times(to.scale / home.scale);
    to.place.times(WIDTH).plus(grown)
}

fn stands(style: &ClipStyle, place: MaskVector) {
    let miss = MaskVector::new(style.pos_x, style.pos_y)
        .minus(place)
        .length();
    assert!(
        miss < 0.05,
        "{:?} {:?}, ждали {place:?}",
        style.pos_x,
        style.pos_y
    );
}

#[test]
fn a_title_does_not_move_when_attached_and_then_follows() {
    let mut scene = Scene::new();
    scene.follow_from(2.0, |_| {});
    stands(&scene.title_at(2.0), MaskVector::ZERO);
    stands(&scene.title_at(7.0), beside(2.0, 7.0));
    let shown = scene.title_at(7.0);
    assert_eq!(
        (shown.scale_x(), shown.rotation),
        (100.0, 0.0),
        "сам титр не вертится"
    );
    assert_eq!(scene.title_at(4.5).opacity, 0.0, "предмета не видно");
    assert_eq!(scene.title_at(7.0).opacity, 100.0);
}

#[test]
fn size_and_rotation_are_taken_only_when_asked() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |follow| (follow.size, follow.rotation) = (true, true));
    let shown = scene.title_at(8.0);
    assert!((shown.scale_x() - 180.0).abs() < 1e-2);
    assert!((shown.rotation - 24.0).abs() < 1e-3);
}

#[test]
fn the_object_moves_together_with_its_clip() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let before = scene.title_at(6.0);
    let clip = scene.project.editable_clip_mut(scene.clip).unwrap();
    clip.style.pos_x = 100.0;
    let after = scene.title_at(6.0);
    assert!((after.pos_x - before.pos_x - 100.0).abs() < 0.05);
    // Клип увеличили вдвое: предмет дальше от середины, и титр уехал вместе с ним.
    let clip = scene.project.editable_clip_mut(scene.clip).unwrap();
    clip.style.set_scale_axes(200.0, 200.0);
    let grown = scene.title_at(0.0);
    assert!(
        (grown.pos_x - before_home(200.0)).abs() < 0.5,
        "{}",
        grown.pos_x
    );
}

/// Титр над предметом в начале ролика, когда клип сдвинут на сто пикселей и вырос до `percent`.
fn before_home(percent: f32) -> f32 {
    let home = pose(0.0).place.x * WIDTH;
    let growth = percent / 100.0;
    100.0 + home * growth + (0.0 - home) * growth
}

#[test]
fn cutting_and_removing_pieces_keeps_the_title_on_the_object() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let links = LinkPolicy::IgnoreLinks;
    let project = &mut scene.project;
    let right = project.split_clips(&[scene.clip], seconds(6.0), links);
    let right = right.unwrap()[0];
    project
        .delete_clips(&[scene.clip], GapPolicy::Keep, links)
        .unwrap();
    // Первый кусок исчез вместе с предметом, второй показывает его дальше.
    stands(&scene.title_at(8.0), beside(0.0, 8.0));
    assert_eq!(scene.title_at(5.5).opacity, 0.0);
    let clip = scene.project.editable_clip_mut(right).unwrap();
    clip.speed = crate::model::project::Speed::from_multiplier(2.0)
        .unwrap()
        .into();
    stands(&scene.title_at(8.0), beside(0.0, 10.0));
    let clip = scene.project.editable_clip_mut(right).unwrap();
    clip.enabled = false;
    stands(&scene.title_at(8.0), MaskVector::ZERO);
}

#[test]
fn a_mask_on_the_clip_covers_its_object() {
    let mut scene = Scene::new();
    let owner = MaskOwner::Clip;
    let template = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
    let project = &mut scene.project;
    let add = MaskEdit::Add { owner, template };
    project.edit_clip_mask(scene.clip, add).unwrap();
    let mask = project.clip(scene.clip).unwrap().masks().masks()[0].id();
    let follower = Follower::Mask {
        clip: scene.clip,
        mask,
    };
    let at = seconds(1.0);
    let mut follow = project
        .follow_from_here(follower, scene.object, at)
        .unwrap();
    follow.smoothing = 0.0;
    let edit = |follow, seen_at| MaskEdit::Follow {
        mask,
        follow,
        seen_at,
    };
    project
        .edit_clip_mask(scene.clip, edit(Some(follow), at))
        .unwrap();
    let shown = |project: &Project, at: f64| {
        let clip = project.clip(scene.clip).unwrap();
        let sights = project.sights_of(scene.clip);
        let look = clip.shown_mask_at(clip.mask(mask).unwrap(), seconds(at), &sights);
        let x = look.values.get(MaskParameter::PositionX);
        (x, look.values.get(MaskParameter::Width))
    };
    let (start, start_width) = shown(project, 1.0);
    let (x, width) = shown(project, 8.0);
    assert!(start.abs() < 1e-2);
    let growth = pose(8.0).scale / pose(1.0).scale;
    assert!((width / start_width - growth).abs() < 1e-3);
    // Маска приклеена к клипу: его собственный сдвиг её ручек не меняет.
    let clip = project.editable_clip_mut(scene.clip).unwrap();
    clip.style.pos_x = 300.0;
    clip.style.rotation = 40.0;
    let (moved, _) = shown(project, 8.0);
    assert!((moved - x).abs() < 0.05, "{moved} {x}");
    // Отпущенная маска остаётся там, где её видели.
    let seen = seconds(8.0);
    project
        .edit_clip_mask(scene.clip, edit(None, seen))
        .unwrap();
    assert!((shown(project, 2.0).0 - x).abs() < 0.05);
}

#[test]
fn clips_that_follow_each_other_do_not_wait_forever() {
    let mut scene = Scene::new();
    scene.follow_from(0.0, |_| {});
    let follow = *scene.project.clip(scene.title).unwrap().follow().unwrap();
    // Такое не даёт сделать команда, но мог принести файл.
    scene.project.editable_clip_mut(scene.clip).unwrap().follow = Some(follow);
    stands(&scene.title_at(6.0), beside(0.0, 6.0));
}
