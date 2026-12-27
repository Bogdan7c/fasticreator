use super::*;
use crate::model::{
    keyframe::KeyframeParameter,
    motion::{Edge, MotionKind, MovePreset, Subject},
    project::{ClipEdge, GapPolicy, LinkPolicy, MotionEdit},
    shape::{Shape, ShapeKind},
};

fn secs(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

/// Плашка в точке (100, 0) и титр на ней в (130, 10), каждый на своей дорожке.
struct Scene {
    project: Project,
    plate: ClipId,
    title: ClipId,
}

fn at(x: f32, y: f32) -> MaskVector {
    MaskVector::new(x, y)
}

fn placed(place: MaskVector) -> ClipStyle {
    let mut style = ClipStyle::default();
    style.put_middle(place);
    style
}

impl Scene {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let range = TimeRange::new(Time::ZERO, secs(4.0)).unwrap();
        let above = project.add_track(TrackKind::Text, "T2");
        let below = project.add_track(TrackKind::Text, "T1");
        let title = ClipSpec::text("Title", "Anna", range).with_style(placed(at(130.0, 10.0)));
        let title = project.add_clip(above, title).unwrap();
        let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), range);
        let plate = plate.with_style(placed(at(100.0, 0.0)));
        let plate = project.add_clip(below, plate).unwrap();
        Self {
            project,
            plate,
            title,
        }
    }

    fn tied() -> Self {
        let mut scene = Self::new();
        let (title, plate) = (scene.title, scene.plate);
        let tie =
            scene
                .project
                .set_clip_parent(title, Some(plate), secs(0.0), &Knowledge::default());
        assert_eq!(tie, Ok(EditOutcome::Changed));
        scene
    }

    fn shown(&self, clip: ClipId, seconds: f64) -> ClipStyle {
        let sights = self.project.sights_of(clip, &Knowledge::default());
        let clip = self.project.clip(clip).unwrap();
        clip.shown_style_at(secs(seconds), &sights)
    }

    fn change(&mut self, clip: ClipId, change: impl FnOnce(&mut ClipStyle)) {
        let mut style = self.project.clip(clip).unwrap().style().clone();
        change(&mut style);
        self.project
            .set_clip_style(clip, style, &Knowledge::default())
            .unwrap();
    }
}

fn near(one: MaskVector, other: MaskVector) {
    assert!(one.minus(other).length() < 0.05, "{one:?} вместо {other:?}");
}

/// Привязка ничего не сдвигает, а дальше титр едет, растёт и поворачивается вместе с плашкой.
#[test]
fn a_title_goes_with_its_plate() {
    let mut scene = Scene::tied();
    near(scene.shown(scene.title, 0.0).middle(), at(130.0, 10.0));
    let plate = scene.plate;
    scene.change(plate, |style| {
        style.put_middle(at(-200.0, 50.0));
        style.rotation = 90.0;
        style.set_scale_axes(200.0, 200.0);
    });
    let shown = scene.shown(scene.title, 0.0);
    near(shown.middle(), at(-220.0, 110.0));
    assert_eq!((shown.scale_x(), shown.rotation), (200.0, 90.0));
    // Свои ручки титра при этом прежние, и правка на экране возвращается в них же.
    let clip = scene.project.clip(scene.title).unwrap();
    near(clip.style().middle(), at(130.0, 10.0));
    let sights = scene.project.sights_of(scene.title, &Knowledge::default());
    let own = clip.knobs_for_shown(&shown, secs(0.0), &sights);
    near(own.middle(), at(130.0, 10.0));
}

/// Отпущенный титр остаётся там, где его видят.
#[test]
fn a_released_title_stays_on_screen() {
    let mut scene = Scene::tied();
    let (title, plate) = (scene.title, scene.plate);
    scene.change(plate, |style| style.pos_x += 300.0);
    scene
        .project
        .set_clip_parent(title, None, secs(1.0), &Knowledge::default())
        .unwrap();
    near(scene.shown(title, 1.0).middle(), at(430.0, 10.0));
    scene.change(plate, |style| style.pos_x += 300.0);
    near(scene.shown(title, 1.0).middle(), at(430.0, 10.0));
}

/// Плашку удалили — титр не прыгнул. Разрезали — титр едет за той половиной, что на экране.
#[test]
fn edits_of_the_plate_do_not_lose_the_title() {
    let mut scene = Scene::tied();
    let (title, plate) = (scene.title, scene.plate);
    let right = scene.project.split_clip(plate, secs(2.0)).unwrap();
    scene.change(right, |style| style.pos_y += 70.0);
    near(scene.shown(title, 1.0).middle(), at(130.0, 10.0));
    near(scene.shown(title, 3.0).middle(), at(130.0, 80.0));
    let mut without = scene.project.clone();
    without
        .delete_clips(
            &[plate, right],
            GapPolicy::Keep,
            LinkPolicy::IgnoreLinks,
            &Knowledge::default(),
        )
        .unwrap();
    let clip = without.clip(title).unwrap();
    assert_eq!(clip.belonging(), None);
    near(clip.style().middle(), at(130.0, 10.0));
}

/// Круга не выйдет: плашка не может принадлежать своему титру, а титр — самому себе.
#[test]
fn a_parent_cannot_belong_to_its_child() {
    let mut scene = Scene::tied();
    let (title, plate) = (scene.title, scene.plate);
    for (child, parent) in [(plate, title), (title, title)] {
        assert_eq!(
            scene
                .project
                .set_clip_parent(child, Some(parent), secs(0.0), &Knowledge::default()),
            Err(ClipOpError::ParentRejected)
        );
    }
    let offered: Vec<_> = scene
        .project
        .parents_for(plate)
        .iter()
        .map(|it| it.id())
        .collect();
    assert!(offered.is_empty(), "{offered:?}");
}

fn grouped() -> (Scene, ClipId) {
    let mut scene = Scene::new();
    let clips = [scene.title, scene.plate];
    let middle = at(110.0, 0.0);
    let group = scene
        .project
        .group_clips(&clips, middle, secs(0.0), &Knowledge::default())
        .unwrap();
    (scene, group)
}

/// Группа ведёт всех, гасит всех и двигает всех своим появлением.
#[test]
fn a_group_leads_everything_inside() {
    let (mut scene, group) = grouped();
    near(scene.shown(scene.title, 0.0).middle(), at(130.0, 10.0));
    scene.change(group, |style| {
        style.pos_x += 50.0;
        style.opacity = 40.0;
    });
    near(scene.shown(scene.plate, 0.0).middle(), at(150.0, 0.0));
    assert_eq!(scene.shown(scene.title, 0.0).opacity, 40.0);

    let movement = MovePreset::Pop.movement(Subject::Picture);
    let edge = Edge::In;
    let pop = MotionEdit::Add(MotionKind::Move { edge, movement });
    scene
        .project
        .edit_clip_motion(group, pop, &Knowledge::default())
        .unwrap();
    let sights = scene.project.sights_of(scene.title, &Knowledge::default());
    let title = scene.project.clip(scene.title).unwrap();
    let start = title.posed_look_at(secs(0.0), &sights);
    assert_eq!((start.scale, start.opacity), ([0.0; 2], 0.0));
    near(start.middle, at(160.0, 0.0));
    let settled = title.posed_look_at(secs(2.0), &sights);
    near(settled.middle, at(180.0, 10.0));
}

/// Группу копируют, двигают и удаляют вместе со всем, что внутри; копия ведёт свои копии.
#[test]
fn a_group_is_copied_and_deleted_whole() {
    let (mut scene, group) = grouped();
    let fragment = scene.project.copy_clip_fragment(&[group]).unwrap();
    let pasted = scene
        .project
        .paste_clip_fragment(&fragment, secs(10.0), LinkPolicy::IgnoreLinks)
        .unwrap();
    assert_eq!(pasted.len(), 3);
    let copy = pasted
        .iter()
        .copied()
        .find(|id| scene.project.clip(*id).unwrap().is_group())
        .unwrap();
    let mut inside = scene.project.members_of(copy);
    inside.sort();
    let mut others: Vec<_> = pasted.iter().copied().filter(|id| *id != copy).collect();
    others.sort();
    assert_eq!(inside, others);
    let deleted = scene
        .project
        .delete_clips(
            &[group],
            GapPolicy::Keep,
            LinkPolicy::IgnoreLinks,
            &Knowledge::default(),
        )
        .unwrap();
    assert_eq!(deleted.len(), 3);
    assert!(scene.project.clip(scene.title).is_none());
    assert!(scene.project.clip(copy).is_some());
}

/// Распущенная группа оставляет клипы на местах, а вложенная отдаёт их своей.
#[test]
fn ungrouping_moves_nothing() {
    let (mut scene, inner) = grouped();
    let outer = scene
        .project
        .group_clips(&[inner], at(0.0, 0.0), secs(0.0), &Knowledge::default())
        .unwrap();
    scene.change(inner, |style| style.rotation = 30.0);
    scene.change(outer, |style| style.pos_x = -500.0);
    let before = scene.shown(scene.title, 1.0);
    scene
        .project
        .ungroup_clip(inner, secs(1.0), &Knowledge::default())
        .unwrap();
    let after = scene.shown(scene.title, 1.0);
    near(after.middle(), before.middle());
    assert!((after.rotation - before.rotation).abs() < 0.01);
    assert_eq!(scene.project.members_of(outer).len(), 2);
    scene
        .project
        .ungroup_clip(outer, secs(1.0), &Knowledge::default())
        .unwrap();
    near(scene.shown(scene.title, 1.0).middle(), before.middle());
    assert!(scene.project.clip(outer).is_none());
}

/// Группа внутри составного клипа остаётся группой, а отдельная копия монтажа ведёт свои клипы.
#[test]
fn a_group_survives_folding_into_a_compound_clip() {
    let (mut scene, group) = grouped();
    let folded = scene
        .project
        .fold_into_compound(&[group], LinkPolicy::IgnoreLinks, &Knowledge::default())
        .unwrap();
    let inside = crate::model::project::SequenceId::Compound(folded.compound);
    scene
        .project
        .in_sequence(inside, |project| {
            let mut members = project.members_of(group);
            members.sort();
            let mut expected = vec![scene.title, scene.plate];
            expected.sort();
            assert_eq!(members, expected);
        })
        .unwrap();
    let clip = folded.clips[0];
    scene.project.make_compound_independent(clip).unwrap();
    let groups = scene.project.sequences().map(|(_, montage)| {
        let clips: Vec<_> = montage.clips().collect();
        clips
            .iter()
            .filter(|clip| clip.is_group())
            .map(|group| {
                let id = group.id();
                clips.iter().filter(|clip| clip.belongs_to(id)).count()
            })
            .collect::<Vec<_>>()
    });
    let groups: Vec<_> = groups.flatten().collect();
    assert!(
        !groups.is_empty() && groups.iter().all(|inside| *inside == 2),
        "{groups:?}"
    );
}

/// Ключи титра под плашкой прежние, а путь его на экране — сумма обоих.
#[test]
fn keys_of_the_child_add_to_the_parent() {
    let mut scene = Scene::tied();
    let title = scene.title;
    let place = KeyframeParameter::Position;
    let style = scene.project.clip(title).unwrap().style().clone();
    for (seconds, by) in [(0.0, 0.0), (2.0, 100.0)] {
        let value = property::KnobValue::from(at(style.pos_x + by, style.pos_y));
        scene
            .project
            .set_clip_keyframe(title, place, secs(seconds), value)
            .unwrap();
    }
    let plate = scene.plate;
    scene.change(plate, |style| style.pos_y += 40.0);
    near(scene.shown(title, 2.0).middle(), at(230.0, 50.0));
    scene
        .project
        .set_clip_parent(title, None, secs(2.0), &Knowledge::default())
        .unwrap();
    near(scene.shown(title, 0.0).middle(), at(130.0, 50.0));
    let trimmed = scene.project.trim_clip(title, ClipEdge::End, secs(3.0));
    assert!(trimmed.is_ok());
}

/// Клип длиннее группы положили внутрь: группа выросла до него, а до чужого клипа — не дальше.
#[test]
fn a_group_grows_over_what_is_put_inside() {
    let (mut scene, group) = grouped();
    let range = TimeRange::new(secs(3.0), secs(9.0)).unwrap();
    let track = scene.project.add_track(TrackKind::Text, "T3");
    let late = ClipSpec::text("Late", "Late", range);
    let late = scene.project.add_clip(track, late).unwrap();
    let mut crowded = scene.project.clone();
    let row = crowded.track_of_clip(group).unwrap().id();
    let range = TimeRange::new(secs(6.0), secs(7.0)).unwrap();
    crowded
        .add_clip(row, ClipSpec::text("Other", "Other", range))
        .unwrap();
    for (project, end) in [(&mut scene.project, 9.0), (&mut crowded, 6.0)] {
        project
            .set_clip_parent(late, Some(group), secs(3.0), &Knowledge::default())
            .unwrap();
        assert_eq!(project.clip(group).unwrap().end(), secs(end));
    }
}
