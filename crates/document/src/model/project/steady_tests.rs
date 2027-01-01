#![allow(clippy::unwrap_used)]
use super::*;
use crate::model::{
    knowledge::Told,
    mask::{MaskOwner, MaskParameter, MaskShape, MaskTemplate, MaskVector},
    project::{DrawnBox, Follower, GapPolicy, LinkPolicy, MaskEdit, TrackFor, TrackingEdit},
    steadiness::SteadyPath,
    time::Time,
    tracking::scene::{Scene, WIDTH, seconds},
};
use std::sync::Arc;

/// Кадр сдвинут, приближен в полтора раза и повёрнут на прямой угол: перепутать порядок действий
/// незаметно нельзя.
#[derive(Debug)]
struct Turned;

impl essence::Essence for Turned {
    fn tell(&self, words: &mut essence::Words<'_>) {
        words.word("Turned");
    }
}

const SHIFT: MaskVector = MaskVector::new(0.02, -0.01);
const GROWTH: f32 = 1.5;

impl SteadyPath for Turned {
    fn place(&self, _: Time, point: MaskVector) -> MaskVector {
        let moved = point.plus(SHIFT).times(GROWTH);
        MaskVector::new(-moved.y, moved.x)
    }

    fn origin(&self, _: Time, point: MaskVector) -> MaskVector {
        let straight = MaskVector::new(point.y, -point.x);
        straight.times(1.0 / GROWTH).minus(SHIFT)
    }

    fn turn(&self, _: Time) -> (f32, f32) {
        (GROWTH, 90.0)
    }
}

/// Сцена, где ролик выправлен.
fn steadied() -> Scene {
    let mut scene = Scene::new();
    scene
        .project
        .set_clip_steadiness(scene.clip, Some(Steadiness::default()))
        .unwrap();
    show(&mut scene, &(Arc::new(Turned) as Arc<dyn SteadyPath>));
    scene
}

/// На все просьбы сцены готов один и тот же путь.
fn show(scene: &mut Scene, path: &Arc<dyn SteadyPath>) {
    let orders = scene.project.steady_orders().into_iter();
    let ready = orders.map(|order| {
        let picture = SteadyPicture::new(path.clone());
        let question = scene.project.steady_question(order).unwrap();
        (question, Told::Exact(Some(picture)))
    });
    scene.knowledge = scene.knowledge.with_steady_pictures(ready.collect());
}

/// Где на экране середина предмета, если ролик выправлен.
fn expected(at: f64) -> MaskVector {
    let place = crate::model::tracking::scene::pose(at).place;
    Turned.place(seconds(at), place).times(WIDTH)
}

/// Куда за три секунды уходит то, что при привязке стояло в середине кадра. Предмет растёт, и
/// расстояние до него растёт вместе с ним; `turned` — ходит ли привязанное ещё и вокруг него.
fn carried(turned: f32) -> MaskVector {
    let away = expected(0.0).times(-1.0);
    expected(3.0).plus(away.turned(turned).times(1.3))
}

#[test]
fn a_title_and_a_mask_go_with_the_steadied_frame() {
    let mut scene = steadied();
    scene.follow_from(0.0, |_| {});
    let now = scene.title_at(3.0);
    let (moved, wanted) = (MaskVector::new(now.pos_x, now.pos_y), carried(0.0));
    assert!(moved.minus(wanted).length() < 0.1, "{moved:?} {wanted:?}");
    scene.follow_from(0.0, |follow| {
        (follow.size, follow.rotation) = (true, true);
    });
    let (start, now) = (scene.title_at(0.0), scene.title_at(3.0));
    // Рост и поворот самого кадра были и в момент привязки, поэтому виден только предмет.
    assert!((now.rotation - start.rotation - 9.0).abs() < 1e-3);
    assert!((now.scale / start.scale - 1.3).abs() < 1e-3);

    let template = MaskTemplate::centered(MaskShape::Ellipse, (100.0, 100.0));
    let owner = MaskOwner::Clip;
    let add = MaskEdit::Add { owner, template };
    scene
        .project
        .edit_clip_mask(scene.clip, add, &scene.knowledge)
        .unwrap();
    let mask = scene.project.clip(scene.clip).unwrap().masks().masks()[0].id();
    let clip = scene.clip;
    let follower = Follower::Mask { clip, mask };
    let follow =
        scene
            .project
            .follow_from_here(follower, scene.object, Time::ZERO, &scene.knowledge);
    let follow = follow.map(|follow| crate::model::tracking::Follow {
        smoothing: 0.0,
        ..follow
    });
    let edit = MaskEdit::Follow {
        mask,
        follow,
        seen_at: Time::ZERO,
    };
    scene
        .project
        .edit_clip_mask(clip, edit, &scene.knowledge)
        .unwrap();
    let place = |at: f64| {
        let clip = scene.project.clip(clip).unwrap();
        let sights = scene.project.sights_of(clip.id(), &scene.knowledge);
        let mask = clip.mask(mask).unwrap();
        let look = clip.shown_mask_at(mask, seconds(at), &sights).values;
        MaskVector::new(
            look.get(MaskParameter::PositionX),
            look.get(MaskParameter::PositionY),
        )
    };
    let (moved, wanted) = (place(3.0), carried(9.0));
    assert!(moved.minus(wanted).length() < 0.1, "{moved:?} {wanted:?}");
}

#[test]
fn a_box_drawn_on_the_steadied_picture_marks_the_right_place_of_the_file() {
    let scene = steadied();
    let drawn = DrawnBox {
        center: expected(2.0),
        size: MaskVector::new(120.0, 60.0),
    };
    let subject = TrackFor::Clip(scene.clip);
    let place = scene
        .project
        .track_place(subject, seconds(2.0), drawn, &scene.knowledge)
        .unwrap();
    let there = crate::model::tracking::scene::pose(2.0).place;
    assert!(place.outline.center.minus(there).length() < 1e-4);
    assert!((place.outline.size.x - 120.0 / WIDTH / GROWTH).abs() < 1e-5);
}

/// Отрезок файла, который просит клип, в секундах.
fn span(scene: &Scene, clip: ClipId) -> (f64, f64) {
    let span = scene.project.steady_order_of(clip).unwrap().span;
    (
        span.start().as_secs_f64().round(),
        span.end().as_secs_f64().round(),
    )
}

#[test]
fn pieces_that_stand_together_wait_for_one_answer() {
    let mut scene = steadied();
    let cut = |scene: &mut Scene, clip, at| {
        let links = LinkPolicy::IgnoreLinks;
        let halves = scene.project.split_clips(&[clip], seconds(at), links);
        halves.unwrap()[0]
    };
    let first = scene.clip;
    let middle = cut(&mut scene, first, 4.0);
    let last = cut(&mut scene, middle, 7.0);
    assert_eq!(scene.project.steady_orders().len(), 1);
    assert_eq!(span(&scene, middle), (0.0, 10.0));
    // Ответ, который уже есть, годится всем.
    let tracks = scene.project.tracks().to_vec();
    for clip in [scene.clip, middle, last] {
        let clip = scene.project.clip(clip).unwrap();
        assert!(
            scene
                .project
                .steady_picture(&tracks, clip, &scene.knowledge)
                .get()
                .is_some()
        );
    }

    // У куска своя сила: дальше он сам по себе, а остальные его через стык не видят.
    let weak = Steadiness::default().with_strength(10.0);
    scene
        .project
        .set_clip_steadiness(middle, Some(weak))
        .unwrap();
    assert_eq!(span(&scene, scene.clip), (0.0, 4.0));
    assert_eq!(span(&scene, middle), (4.0, 7.0));
    assert_eq!(span(&scene, last), (7.0, 10.0));
    let usual = Some(Steadiness::default());
    scene.project.set_clip_steadiness(middle, usual).unwrap();

    // Середину вырезали со сдвигом: куски всё ещё вплотную, и приближение у них одно.
    let delete = scene.project.delete_clips(
        &[middle],
        GapPolicy::Close,
        LinkPolicy::IgnoreLinks,
        &scene.knowledge,
    );
    delete.unwrap();
    assert_eq!(span(&scene, last), (0.0, 10.0));
    // Последний кусок убрали совсем: то, что было на нём, больше не мешает.
    let delete = scene.project.delete_clips(
        &[last],
        GapPolicy::Keep,
        LinkPolicy::IgnoreLinks,
        &scene.knowledge,
    );
    delete.unwrap();
    assert_eq!(span(&scene, scene.clip), (0.0, 4.0));
}

#[test]
fn only_filmed_clips_and_their_own_objects_are_accepted() {
    let mut scene = Scene::new();
    let wish = Steadiness::default();
    let title = scene.project.set_clip_steadiness(scene.title, Some(wish));
    assert_eq!(title, Err(ClipOpError::TrackKindMismatch));
    let foreign = wish.with_mode(SteadyMode::Object(ObjectId::from_value(999)));
    let foreign = scene.project.set_clip_steadiness(scene.clip, Some(foreign));
    assert_eq!(foreign, Err(ClipOpError::ObjectNotFound));
    assert_eq!(
        scene.project.set_clip_steadiness(scene.clip, None),
        Ok(EditOutcome::Unchanged)
    );
    let held = wish.with_mode(SteadyMode::Object(scene.object));
    scene
        .project
        .set_clip_steadiness(scene.clip, Some(held))
        .unwrap();
    let remove = TrackingEdit::Remove {
        object: scene.object,
    };
    scene
        .project
        .edit_tracking(remove, &scene.knowledge)
        .unwrap();
    assert!(
        scene
            .project
            .clip(scene.clip)
            .unwrap()
            .steadiness()
            .is_none()
    );
}

#[test]
fn a_ready_answer_is_not_an_edit() {
    let mut scene = steadied();
    let nothing = Knowledge::default();
    let before = scene.project.clone();
    show(&mut scene, &(Arc::new(Turned) as Arc<dyn SteadyPath>));
    assert_eq!(scene.project, before);
    let tracks = scene.project.tracks().to_vec();
    let clip = scene.project.clip(scene.clip).unwrap();
    assert!(
        scene
            .project
            .steady_picture(&tracks, clip, &scene.knowledge)
            .get()
            .is_some()
    );
    assert!(
        scene
            .project
            .steady_picture(&tracks, clip, &nothing)
            .get()
            .is_none()
    );
}

/// Камера дрожит, а стабилизация возвращает каждый кадр ровно на место.
#[derive(Debug)]
struct Unshaken;

impl essence::Essence for Unshaken {
    fn tell(&self, words: &mut essence::Words<'_>) {
        words.word("Unshaken");
    }
}

fn shake(at: Time) -> MaskVector {
    let is_even = (at.as_secs_f64() * 30.0).round() as i64 % 2 == 0;
    MaskVector::new(if is_even { 0.01 } else { -0.01 }, 0.0)
}

impl SteadyPath for Unshaken {
    fn place(&self, at: Time, point: MaskVector) -> MaskVector {
        point.minus(shake(at))
    }

    fn origin(&self, at: Time, point: MaskVector) -> MaskVector {
        point.plus(shake(at))
    }

    fn turn(&self, _: Time) -> (f32, f32) {
        (1.0, 0.0)
    }
}

#[test]
fn a_smoothed_title_does_not_take_the_removed_shake_back() {
    let mut scene = steadied();
    let mut points = crate::model::tracking::scene::path().points().to_vec();
    for point in &mut points {
        let shake = shake(point.from);
        point.pose.place = point.pose.place.plus(shake);
        point.surface = point.surface.map(|corner| corner.plus(shake));
    }
    let mend = TrackingEdit::Mend {
        object: scene.object,
        path: crate::model::tracking::MotionPath::new(points).unwrap(),
        checked: None,
    };
    scene.project.edit_tracking(mend, &scene.knowledge).unwrap();
    show(&mut scene, &(Arc::new(Unshaken) as Arc<dyn SteadyPath>));
    scene.follow_from(1.0, |follow| follow.smoothing = 10.0);
    // Предмет на выправленном кадре едет ровно: и титр каждый кадр проходит одно и то же.
    let place = |frame: u32| scene.title_at(1.0 + f64::from(frame) / 30.0).pos_x;
    let steps: Vec<f32> = (0..30)
        .map(|frame| place(frame + 1) - place(frame))
        .collect();
    let (least, most) = steps
        .iter()
        .fold((f32::MAX, f32::MIN), |(least, most), step| {
            (least.min(*step), most.max(*step))
        });
    assert!(most - least < 0.1, "{least} … {most}");
}
