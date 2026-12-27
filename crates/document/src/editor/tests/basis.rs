#![allow(clippy::unwrap_used)]
//! Правка, которой нужно посчитанное: на прошлом числе её не подтверждают.
use super::*;
use crate::{
    editor::{HistorySize, PhysicsEdit, SaveState},
    model::{
        ear::{Ear, EarSource, SoundSpectrum},
        ids::ClipId,
        knowledge::{Question, Told},
        mask::MaskVector,
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        motion::{Cycle, CycleKind, MotionKind, Subject},
        physics::{LinkKind, Physics, PhysicsRole, Ride},
        project::{ClipSpec, MotionEdit, Speed, TrackKind, TrackingEdit},
        shape::{LineEnd, Shape, ShapeKind},
        steadiness::{Steadiness, SteadyPath, SteadyPicture},
        test_support_bodies::TellsRide,
        time::{Time, TimeRange},
        tracking::scene::Scene,
    },
    test_support::Viewer,
};
use std::sync::Arc;

fn seconds(value: f64) -> Time {
    Time::try_from_secs_f64(value).unwrap()
}

fn range(start: f64, end: f64) -> TimeRange {
    TimeRange::new(seconds(start), seconds(end)).unwrap()
}

/// Тело уехало вниз на `down` точек.
fn gone(down: f32) -> Ride {
    Ride {
        start: MaskVector::ZERO,
        place: MaskVector::new(0.0, down),
        turn: 0.0,
    }
}

/// Коробка, которая падает, и верёвка, которую за неё цепляют.
struct Falling {
    project: Project,
    knowledge: Knowledge,
    rope: ClipId,
    boxed: ClipId,
}

impl Falling {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let frame = project.settings().frame_size();
        let mut put = |kind: ShapeKind, role: PhysicsRole| {
            let track = project.add_track(TrackKind::Text, "T");
            let spec = ClipSpec::shape(Shape::fitting(kind, frame), range(0.0, 4.0));
            let spec = spec.with_physics(Physics::new(role));
            project.add_clip(track, spec).unwrap()
        };
        let boxed = put(ShapeKind::Rectangle, PhysicsRole::Solid);
        let rope = put(ShapeKind::Line, PhysicsRole::Link(LinkKind::Rope));
        Self {
            project,
            knowledge: Knowledge::default(),
            rope,
            boxed,
        }
    }

    /// Физика посчитана для нынешнего документа и о месте коробки говорит `told`.
    fn told(&mut self, told: Told<Ride>) {
        let bodies = Some(Arc::new(TellsRide(told)) as _);
        self.knowledge = self.knowledge.with_bodies(&self.project, bodies);
    }

    /// Верёвку цепляют за коробку в ста точках под серединой кадра. Коробка к третьей секунде уже упала.
    fn hold_on(&self) -> EditorCommand {
        EditorCommand::EditPhysics {
            clip: self.rope,
            edit: PhysicsEdit::Grip {
                end: LineEnd::Start,
                held: Some((self.boxed, MaskVector::new(0.0, 100.0))),
                seen_at: seconds(3.0),
            },
        }
    }

    /// За какую высоту коробки держится верёвка, от её середины.
    fn held_at(&self, document: &Project) -> f32 {
        let rope = document.clip(self.rope).unwrap().physics().unwrap();
        rope.grips()[LineEnd::Start as usize]
            .as_ref()
            .unwrap()
            .spot
            .y
    }

    fn unknown_place(&self) -> CommandError {
        CommandError::NotReady(vec![Question::Fall {
            clip: self.boxed,
            at: seconds(3.0),
        }])
    }
}

/// Пока место упавшей коробки не посчитано, правка отвечает отказом и называет вопрос.
#[test]
fn a_command_waits_for_the_place_of_a_fallen_body() {
    let mut scene = Falling::new();
    let command = scene.hold_on();
    let mut document = scene.project.clone();
    // Физику никто не считал.
    let refused = apply_to(
        &mut document,
        Place::MAIN,
        command.clone(),
        Basis::Final(&scene.knowledge),
    );
    assert_eq!(refused, Err(scene.unknown_place()));
    // Посчитано, но для прошлого кадра.
    scene.told(Told::Rough(gone(40.0)));
    let refused = apply_to(
        &mut document,
        Place::MAIN,
        command.clone(),
        Basis::Final(&scene.knowledge),
    );
    assert_eq!(refused, Err(scene.unknown_place()));
    // Отказ части — отказ всей группы, и причина та же.
    let group = EditorCommand::Group(vec![command.clone()]);
    let refused = apply_to(
        &mut document,
        Place::MAIN,
        group,
        Basis::Final(&scene.knowledge),
    );
    assert_eq!(refused, Err(scene.unknown_place()));
    assert_eq!(document, scene.project, "отказ документ не трогает");

    // Окончательный ответ: коробка упала на сто точек, и держатся за её середину.
    scene.told(Told::Exact(Some(gone(100.0))));
    apply_to(
        &mut document,
        Place::MAIN,
        command,
        Basis::Final(&scene.knowledge),
    )
    .unwrap();
    assert!(scene.held_at(&document).abs() < 0.01);
}

/// Окно правит то, что видно: прошлый ответ ему годится, как и раньше.
#[test]
fn the_window_takes_what_is_shown() {
    let mut scene = Falling::new();
    scene.told(Told::Rough(gone(40.0)));
    let mut document = scene.project.clone();
    let basis = Basis::AsShown(&scene.knowledge);
    apply_to(&mut document, Place::MAIN, scene.hold_on(), basis).unwrap();
    assert!((scene.held_at(&document) - 60.0).abs() < 0.01);

    let mut controller = Viewer::new(scene.project.clone());
    controller.learn(scene.knowledge.clone());
    controller.apply(scene.hold_on()).unwrap();
    assert_eq!(*controller.document(), document);
}

/// Точный ответ о другом документе — ответ на другой вопрос.
#[test]
fn an_answer_about_another_document_does_not_fit() {
    let mut scene = Falling::new();
    scene.told(Told::Exact(Some(gone(100.0))));
    let mut moved = scene.project.clone();
    let shift = EditorCommand::MoveClip {
        clip: scene.boxed,
        to_track: moved.tracks()[0].id(),
        start: seconds(0.5),
    };
    // Самой правке посчитанное ни к чему: ждать расчёта она не должна.
    apply_to(
        &mut moved,
        Place::MAIN,
        shift,
        Basis::Final(&Knowledge::default()),
    )
    .unwrap();
    let refused = apply_to(
        &mut moved,
        Place::MAIN,
        scene.hold_on(),
        Basis::Final(&scene.knowledge),
    );
    assert_eq!(refused, Err(scene.unknown_place()));
    // Те же клипы и тот же звук: ответ снова к месту.
    let mut same = scene.project.clone();
    apply_to(
        &mut same,
        Place::MAIN,
        scene.hold_on(),
        Basis::Final(&scene.knowledge),
    )
    .unwrap();
}

/// Кадр выправлен: сдвинут вправо на десятую его ширины.
#[derive(Debug)]
struct Shifted;

const SHIFT: MaskVector = MaskVector::new(0.1, 0.0);

impl SteadyPath for Shifted {
    fn place(&self, _: Time, point: MaskVector) -> MaskVector {
        point.plus(SHIFT)
    }

    fn origin(&self, _: Time, point: MaskVector) -> MaskVector {
        point.minus(SHIFT)
    }

    fn turn(&self, _: Time) -> (f32, f32) {
        (1.0, 0.0)
    }
}

/// Титр сажают на предмет ролика, у которого убирают тряску. Пока путь камеры прошлый, место предмета неизвестно.
#[test]
fn a_command_waits_for_the_steadied_frame() {
    let mut scene = Scene::new();
    let wish = EditorCommand::SetClipSteadiness {
        clip: scene.clip,
        steadiness: Some(Steadiness::default()),
    };
    apply_to(
        &mut scene.project,
        Place::MAIN,
        wish,
        Basis::Final(&scene.knowledge),
    )
    .unwrap();
    let order = scene.project.steady_order_of(scene.clip).unwrap();
    let question = scene.project.steady_question(order).unwrap();
    let learn = |told: Told<SteadyPicture>| {
        let pictures = [(question.clone(), told)].into_iter().collect();
        scene.knowledge.with_steady_pictures(pictures)
    };
    let picture = || SteadyPicture::new(Arc::new(Shifted));
    let (rough, exact) = (
        learn(Told::Rough(picture())),
        learn(Told::Exact(Some(picture()))),
    );
    // Расчёт не вышел: клип показывают как снят, и ждать больше нечего.
    let failed = learn(Told::Exact(None));
    let follow = |knowledge: &Knowledge| {
        let follower = crate::model::project::Follower::Clip(scene.title);
        let follow = scene
            .project
            .follow_from_here(follower, scene.object, seconds(1.0), &exact)
            .unwrap();
        let command = EditorCommand::EditTracking(TrackingEdit::Follow {
            clip: scene.title,
            follow: Some(follow),
            seen_at: seconds(1.0),
        });
        let mut document = scene.project.clone();
        apply_to(&mut document, Place::MAIN, command, Basis::Final(knowledge)).map(|_| document)
    };
    let missing = CommandError::NotReady(vec![Question::Camera {
        source: order.source,
        span: order.span,
    }]);
    assert_eq!(follow(&Knowledge::default()), Err(missing.clone()));
    assert_eq!(follow(&rough), Err(missing));
    assert!(follow(&exact).is_ok() && follow(&failed).is_ok());
}

/// Песня с ударами.
#[derive(Debug)]
struct Drum;

impl SoundSpectrum for Drum {
    fn steps_per_second(&self) -> u32 {
        100
    }

    fn power_between(&self, _: f32, _: f32) -> Vec<f32> {
        let beat = |step| if step % 100 < 8 { 0.5 } else { 0.0 };
        (0..1_000).map(beat).collect()
    }
}

/// Коробка прыгает под песню, и за неё цепляют верёвку. Пока песню не прослушали, где коробка — неизвестно.
#[test]
fn a_command_waits_for_the_heard_sound() {
    let mut scene = Falling::new();
    let project = &mut scene.project;
    project.set_clip_physics(scene.boxed, None).unwrap();
    let song = MediaSourceSpec::new("song", MediaStreams::only(MediaKind::Audio), seconds(9.0));
    let song = project.add_source(song).unwrap();
    let music = project.add_track(TrackKind::Audio, "Music");
    let audio = MediaKind::Audio;
    let spec = ClipSpec::media_stream(
        "song",
        song,
        audio,
        range(0.0, 4.0),
        Time::ZERO,
        Speed::NORMAL,
    );
    project.add_clip(music, spec).unwrap();
    let pulse = Cycle::new(CycleKind::Pulse, Subject::Drawing)
        .heard_by(Ear::new(EarSource::Everything, (20.0, 150.0)));
    let edit = MotionEdit::Add(MotionKind::Cycle(pulse));
    let nothing = Knowledge::default();
    project
        .edit_clip_motion(scene.boxed, edit, &nothing)
        .unwrap();
    project.tie_together(&nothing);
    let file = project.media_source(song).unwrap().content_key();

    let mut document = scene.project.clone();
    let refused = apply_to(
        &mut document,
        Place::MAIN,
        scene.hold_on(),
        Basis::Final(&nothing),
    );
    assert_eq!(
        refused,
        Err(CommandError::NotReady(vec![Question::Sound(file)]))
    );
    // Документ всё ещё связан со звуком прошлого набора: правка обязана взять новый.
    let heard = nothing.heard().with(file, Some(Arc::new(Drum)));
    let heard = nothing.with_heard(heard);
    apply_to(
        &mut document,
        Place::MAIN,
        scene.hold_on(),
        Basis::Final(&heard),
    )
    .unwrap();
    // Файл не читается — это тоже ответ.
    let unreadable = nothing.with_heard(nothing.heard().with(file, None));
    let mut document = scene.project.clone();
    apply_to(
        &mut document,
        Place::MAIN,
        scene.hold_on(),
        Basis::Final(&unreadable),
    )
    .unwrap();
}

/// Новые ответы служб — не правка: версия, история, сохранность и сам документ прежние.
#[test]
fn learning_is_not_an_edit() {
    let mut scene = Falling::new();
    scene.told(Told::Exact(Some(gone(100.0))));
    let mut controller = Viewer::new(scene.project.clone());
    controller.apply(scene.hold_on()).unwrap();
    controller.undo().unwrap();
    let state = |controller: &Viewer| -> (_, HistorySize, SaveState, bool, bool) {
        (
            controller.revision(),
            controller.history_size(),
            controller.save_state(),
            controller.can_undo(),
            controller.can_redo(),
        )
    };
    let (before, document) = (state(&controller), controller.document().clone());
    let known = controller.knowledge().revision();
    let mut other = Project::new(Default::default());
    let song = MediaStreams::only(MediaKind::Audio);
    let song = other.add_source(MediaSourceSpec::new("song", song, seconds(1.0)));
    let file = other.media_source(song.unwrap()).unwrap().content_key();
    let heard = scene.knowledge.heard().with(file, None);
    controller.learn(scene.knowledge.with_heard(heard));
    assert!(controller.knowledge().revision() > known);
    assert_eq!(state(&controller), before);
    assert_eq!(*controller.document(), document);
    // Ни одна часть документа не скопирована.
    let shell = size_of::<Project>();
    assert_eq!(document.weight_apart(controller.document()), shell);
    controller.redo().unwrap();
}
