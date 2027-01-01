#![allow(clippy::unwrap_used)]
use super::*;
use crate::model::{
    knowledge::Knowledge,
    mask::{ClueSide, MaskObject, MaskOwner, MaskShape, MaskTemplate, ObjectClue, ObjectEdge},
    media::{FileContent, MediaKind, MediaStreams},
    project::{Follower, LinkPolicy, MaskEdit, TrackingEdit, TrackingOutcome},
    settings::FrameSize,
    time::{Time, TimeRange},
    tracking::{
        WhenHidden,
        scene::{Scene, WIDTH, object_spec, path, seconds},
    },
};

/// Содержимое файла под этим номером.
fn film(number: u64) -> ContentMark {
    format!("{number}-{number:032x}").parse().unwrap()
}

/// Под прежним именем теперь это видео; длина и потоки у него те же.
fn put(project: &mut Project, source: MediaId, content: Option<ContentMark>) {
    let streams = MediaStreams::only(MediaKind::Video);
    let found = FileContent::new(streams, seconds(20.0)).unwrap();
    let frame = FrameSize::new(WIDTH as u32, 1080).unwrap();
    let found = found.with_frame_size(frame).unwrap().with_mark(content);
    let found = content.map(|_| found);
    project.renew_media_source(source, found).unwrap();
}

/// Сцена, где содержимое файла известно, и за новым предметом едут титр и маска клипа.
struct Street {
    scene: Scene,
    object: ObjectId,
    mask: MaskId,
}

impl Street {
    fn new() -> Self {
        let mut scene = Scene::new();
        let recognized = scene.project.recognize_media_source(scene.media, film(1));
        recognized.unwrap();
        let ellipse = MaskEdit::Add {
            owner: MaskOwner::Clip,
            template: MaskTemplate::centered(MaskShape::Ellipse, (WIDTH, 1080.0)),
        };
        let mask = add(&mut scene, ellipse);
        let clip = scene.clip;
        let object = track(&mut scene, Follower::Mask { clip, mask });
        let title = Follower::Clip(scene.title);
        let follow = scene
            .project
            .follow_from_here(title, object, Time::ZERO, &scene.knowledge);
        let follow = TrackingEdit::Follow {
            clip: scene.title,
            follow,
            seen_at: Time::ZERO,
        };
        edit(&mut scene, follow);
        Self {
            scene,
            object,
            mask,
        }
    }

    fn on(&self, clip: ClipId) -> Vec<FormerWork> {
        let clip = self.scene.project.clip(clip).unwrap();
        self.scene.project.former_work_on(clip)
    }

    fn made_from(&self) -> MadeFrom {
        let object = self.scene.project.tracked_objects().get(self.object);
        self.scene.project.path_made_from(object.unwrap())
    }
}

fn edit(scene: &mut Scene, edit: TrackingEdit) -> TrackingOutcome {
    let knowledge = scene.knowledge.clone();
    scene.project.edit_tracking(edit, &knowledge).unwrap()
}

fn track(scene: &mut Scene, follower: Follower) -> ObjectId {
    let add = TrackingEdit::Add {
        object: Box::new(object_spec(scene.media)),
        attach: Some(follower),
        at: Time::ZERO,
        lay: None,
        when_hidden: WhenHidden::default(),
    };
    let TrackingOutcome::Added(object) = edit(scene, add) else {
        panic!("предмет не добавлен");
    };
    object
}

fn mask_edit(scene: &mut Scene, edit: MaskEdit) -> EditOutcome {
    let known = Knowledge::default();
    scene
        .project
        .edit_clip_mask(scene.clip, edit, &known)
        .unwrap()
}

fn add(scene: &mut Scene, edit: MaskEdit) -> MaskId {
    mask_edit(scene, edit);
    let clip = scene.project.clip(scene.clip).unwrap();
    clip.masks().masks().last().unwrap().id()
}

/// Файл подменили: и титр, и маска держатся на пути из прежнего видео. Сам путь при этом прежний. Вернули прежнее видео — и говорить снова не о чем.
#[test]
fn a_path_from_the_former_video_is_named_wherever_it_leads() {
    let mut street = Street::new();
    let (clip, title) = (street.scene.clip, street.scene.title);
    assert_eq!(street.made_from(), MadeFrom::Current);
    assert!(street.on(clip).is_empty() && street.on(title).is_empty());
    let before = street.scene.project.tracked_objects().clone();

    put(&mut street.scene.project, street.scene.media, Some(film(2)));
    assert_eq!(street.made_from(), MadeFrom::Former);
    assert_eq!(street.on(clip), [FormerWork::Path(street.object)]);
    assert_eq!(street.on(title), [FormerWork::Path(street.object)]);
    assert!(*street.scene.project.tracked_objects() == before);
    let clips = street
        .scene
        .project
        .clips_of_former_work(Some(street.scene.media));
    assert_eq!(clips.len(), 2);
    let none = street
        .scene
        .project
        .clips_of_former_work(Some(MediaId::from_value(999)));
    assert!(none.is_empty());

    // Прочесть файл не вышло: какое там видео, не знает никто.
    put(&mut street.scene.project, street.scene.media, None);
    assert_eq!(street.made_from(), MadeFrom::Unknown);
    assert!(street.on(clip).is_empty());
    put(&mut street.scene.project, street.scene.media, Some(film(1)));
    assert_eq!(street.made_from(), MadeFrom::Current);
}

/// В старом проекте примет нет: нынешний файл берут за верный молча, а о подмене после этого говорят.
#[test]
fn an_old_project_trusts_the_file_it_sees_first() {
    let mut scene = Scene::new();
    let object = scene.object;
    let made_from = |scene: &Scene| {
        let object = scene.project.tracked_objects().get(object).unwrap();
        scene.project.path_made_from(object)
    };
    assert_eq!(made_from(&scene), MadeFrom::Unknown);
    let media = scene.media;
    scene
        .project
        .recognize_media_source(media, film(1))
        .unwrap();
    assert_eq!(made_from(&scene), MadeFrom::Current);
    put(&mut scene.project, media, Some(film(2)));
    assert_eq!(made_from(&scene), MadeFrom::Former);
}

/// Путь нашли заново: он о нынешнем видео, а проверенное на прежнем забыто. Починка одного куска прежний путь новым не делает.
#[test]
fn only_a_whole_new_path_belongs_to_the_new_video() {
    let mut street = Street::new();
    let (media, object) = (street.scene.media, street.object);
    put(&mut street.scene.project, media, Some(film(2)));
    let mend = TrackingEdit::Mend {
        object,
        path: path(),
        checked: Some(seconds(1.0)),
    };
    edit(&mut street.scene, mend);
    assert_eq!(street.made_from(), MadeFrom::Former);
    let retrack = TrackingEdit::Retrack {
        object,
        path: path(),
    };
    edit(&mut street.scene, retrack);
    assert_eq!(street.made_from(), MadeFrom::Current);
    let known = street.scene.project.tracked_objects().get(object).unwrap();
    assert!(known.checked().is_empty());
    assert!(street.on(street.scene.title).is_empty());
}

/// Человек посмотрел и сказал, что путь годится: пометка ушла, а сам путь тот же. Говорить так не о чем — правки нет.
#[test]
fn a_person_may_say_that_the_path_is_right() {
    let mut street = Street::new();
    let (media, object) = (street.scene.media, street.object);
    let looks_right = TrackingEdit::LooksRight { object };
    let unchanged = TrackingOutcome::Edited(EditOutcome::Unchanged);
    assert_eq!(edit(&mut street.scene, looks_right.clone()), unchanged);
    put(&mut street.scene.project, media, Some(film(2)));
    let path = |street: &Street| {
        let known = street.scene.project.tracked_objects().get(object);
        known.unwrap().path().clone()
    };
    let before = (path(&street), street.scene.project.clone());
    let changed = TrackingOutcome::Edited(EditOutcome::Changed);
    assert_eq!(edit(&mut street.scene, looks_right.clone()), changed);
    assert_eq!(street.made_from(), MadeFrom::Current);
    assert!(path(&street) == before.0 && street.scene.project != before.1);
    assert_eq!(edit(&mut street.scene, looks_right), unchanged);
    // Подменили ещё раз — прежнее согласие было не об этом видео.
    put(&mut street.scene.project, media, Some(film(3)));
    assert_eq!(street.made_from(), MadeFrom::Former);
}

/// Вырезанный предмет помнит, на каком видео его показали. Новый край и мазок кистью показа не заменяют, а щелчок по новому видео — заменяет.
#[test]
fn a_cut_out_object_remembers_the_video_it_was_shown_on() {
    let mut street = Street::new();
    let shown = |at: f32| MaskObject {
        shown_at: seconds(1.0),
        frame: None,
        clues: vec![ObjectClue {
            at: [at, 0.5],
            side: ClueSide::Object,
        }],
        reading: None,
        edge: ObjectEdge::Soft,
        fixes: Vec::new(),
    };
    let cut_out = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::cut_out(shown(0.5)),
    };
    let mask = add(&mut street.scene, cut_out);
    let (media, clip) = (street.scene.media, street.scene.clip);
    let object = FormerWork::Path(street.object);
    assert!(street.on(clip).is_empty());
    put(&mut street.scene.project, media, Some(film(2)));
    assert_eq!(street.on(clip), [object, FormerWork::CutOut(mask)]);

    let harder = MaskObject {
        edge: ObjectEdge::Hard,
        ..shown(0.5)
    };
    let object_edit = |object| MaskEdit::Object { mask, object };
    mask_edit(&mut street.scene, object_edit(harder));
    assert_eq!(street.on(clip), [object, FormerWork::CutOut(mask)]);
    mask_edit(&mut street.scene, object_edit(shown(0.6)));
    assert_eq!(street.on(clip), [object]);

    put(&mut street.scene.project, media, Some(film(3)));
    let looks_right = || MaskEdit::LooksRight { mask };
    let said = mask_edit(&mut street.scene, looks_right());
    assert_eq!(
        (said, street.on(clip)),
        (EditOutcome::Changed, vec![object])
    );
    let again = mask_edit(&mut street.scene, looks_right());
    assert_eq!(again, EditOutcome::Unchanged);
    // Обычная маска ничего не вырезает: о ней так не скажешь, её ведёт путь предмета.
    let ordinary = MaskEdit::LooksRight { mask: street.mask };
    let known = Knowledge::default();
    let refused = street.scene.project.edit_clip_mask(clip, ordinary, &known);
    assert_eq!(refused, Err(ClipOpError::MaskShapeRejected));
}

/// Всё это переживает файл проекта.
#[test]
fn a_saved_project_remembers_the_former_video() {
    let mut street = Street::new();
    put(&mut street.scene.project, street.scene.media, Some(film(2)));
    let written = crate::project_file::encode(&street.scene.project).unwrap();
    street.scene.project = crate::project_file::decode(&written).unwrap();
    assert_eq!(
        street.on(street.scene.title),
        [FormerWork::Path(street.object)]
    );
}

/// Экспорт говорит только о том, что попадёт в кадр: не о клипе за краем отрезка и не о выключенном. Сложили всё в графику — видно и внутри неё.
#[test]
fn only_what_is_shown_is_told_before_an_export() {
    let mut street = Street::new();
    put(&mut street.scene.project, street.scene.media, Some(film(2)));
    let (clip, title) = (street.scene.clip, street.scene.title);
    let shown = |street: &Street, from: f64, to: f64| {
        let range = TimeRange::new(seconds(from), seconds(to)).unwrap();
        let clips = street.scene.project.former_work_shown(range);
        let mut clips: Vec<_> = clips.into_iter().map(Clip::id).collect();
        clips.sort_unstable();
        clips
    };
    let mut both = vec![clip, title];
    both.sort_unstable();
    assert_eq!(shown(&street, 0.0, 1.0), both);
    assert!(shown(&street, 11.0, 12.0).is_empty());
    let project = &mut street.scene.project;
    let alone = LinkPolicy::IgnoreLinks;
    project.set_clips_enabled(&[clip], false, alone).unwrap();
    assert_eq!(shown(&street, 0.0, 1.0), [title]);
    let project = &mut street.scene.project;
    project.set_clips_enabled(&[clip], true, alone).unwrap();
    let known = Knowledge::default();
    let folded = project.fold_into_compound(&[clip, title], alone, &known);
    folded.unwrap();
    assert_eq!(shown(&street, 0.0, 1.0), both);
}

/// Отпечатком клипа зовут файлы физики, посчитанной рядом с проектом. Примета в него не входит: картинку она не меняет, а попади она туда — у всех, у кого на сцене есть маска или привязка, физика
/// посчиталась бы заново, и ещё раз после каждого «Looks right».
#[test]
fn the_mark_is_not_in_the_words_that_name_the_physics() {
    let mut street = Street::new();
    let (clip, media) = (street.scene.clip, street.scene.media);
    let clue = ObjectClue {
        at: [0.5, 0.5],
        side: ClueSide::Object,
    };
    let shown = MaskObject {
        shown_at: seconds(1.0),
        frame: None,
        clues: vec![clue],
        reading: None,
        edge: ObjectEdge::Soft,
        fixes: Vec::new(),
    };
    let cut_out = MaskEdit::Add {
        owner: MaskOwner::Clip,
        template: MaskTemplate::cut_out(shown),
    };
    let mask = add(&mut street.scene, cut_out);
    put(&mut street.scene.project, media, Some(film(2)));
    let object = street.object;
    let words = |street: &Street| {
        let project = &street.scene.project;
        let object = project.tracked_objects().get(object).unwrap();
        let clip = project.clip(clip).unwrap();
        essence::text_of(object) + &essence::text_of(clip)
    };
    let before = words(&street);
    assert!(!before.contains("made_from"), "{before}");
    mask_edit(&mut street.scene, MaskEdit::LooksRight { mask });
    edit(&mut street.scene, TrackingEdit::LooksRight { object });
    assert!(street.on(clip).is_empty(), "человек ответил на всё");
    assert_eq!(words(&street), before);
}
