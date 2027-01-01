#![allow(clippy::unwrap_used)]
//! Правка, которой нужно посчитанное: на прошлом числе её не подтверждают.
use super::*;
use crate::{
    editor::{
        CompoundEdit, EditorController, HistorySize, Outdated, PhysicsEdit, SaveState, Signature,
    },
    model::{
        clip_style::StyleEdit,
        ear::{Ear, EarSource, SoundSpectrum},
        ids::ClipId,
        keyframe::StyleParameter,
        knowledge::{Question, Told},
        mask::MaskVector,
        media::{MediaContentKey, MediaKind, MediaSourceSpec, MediaStreams},
        motion::{Cycle, CycleKind, MotionKind, Subject},
        outside::OutsideValue,
        physics::{LinkKind, Physics, PhysicsRole, Ride},
        project::{
            ClipSpec, LinkPolicy, LookEdit, MotionEdit, SequenceId, Speed, TrackKind, TrackingEdit,
        },
        shape::{LineEnd, Shape, ShapeKind},
        steadiness::{Steadiness, SteadyPath, SteadyPicture},
        test_support_bodies::TellsRide,
        time::{Time, TimeRange},
        tracking::scene::Scene,
    },
    test_support::Viewer,
};
use property::{Id, KnobValue};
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

/// Правку подготовили в стороне, а физика тем временем пересчитала коробку. Версия документа прежняя, но верёвку зацепили бы
/// не за то место: готовят заново. Правке, которая о телах не спрашивала, новый ответ не мешает.
#[test]
fn an_edit_prepared_with_other_answers_is_not_published() {
    let mut scene = Falling::new();
    scene.told(Told::Exact(Some(gone(40.0))));
    let mut editor = EditorController::new(scene.project.clone());
    editor.learn(scene.knowledge.clone());
    let owner = Signature::OWNER;
    let prepare = |editor: &EditorController, command: EditorCommand| {
        let stand = editor.standpoint(owner.author, editor.revision()).unwrap();
        let ready = stand.prepare(Place::MAIN, &[], |batch| {
            batch.run(command.clone()).map(|_| ())
        });
        ready.unwrap().0
    };
    let hooked = prepare(&editor, scene.hold_on());
    let edits = vec![StyleEdit::Number(StyleParameter::Opacity, 40.0)];
    let clip = scene.boxed;
    let faded = prepare(&editor, EditorCommand::EditClipStyle { clip, edits });

    scene.told(Told::Exact(Some(gone(100.0))));
    let revision = editor.revision();
    editor.learn(scene.knowledge.clone());
    assert_eq!(editor.revision(), revision);
    assert_eq!(editor.publish(hooked, &owner).err(), Some(Outdated));
    editor.publish(faded, &owner).unwrap();
    // Для нового документа физику считают заново.
    scene.project = editor.confirmed_document().clone();
    scene.told(Told::Exact(Some(gone(100.0))));
    editor.learn(scene.knowledge.clone());
    let hooked = prepare(&editor, scene.hold_on());
    editor.publish(hooked, &owner).unwrap();
    assert!(scene.held_at(editor.confirmed_document()).abs() < 0.01);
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

/// Один смотрит внутрь графики, где падает своя коробка, другой правит главный монтаж. Ответы об обоих мирах лежат рядом, и
/// каждому отвечает свой.
#[test]
fn worlds_of_different_places_live_side_by_side() {
    let mut scene = Falling::new();
    let links = LinkPolicy::PreserveLinks;
    let inner = [scene.boxed, scene.rope];
    let folded = scene
        .project
        .fold_into_compound(&inner, links, &scene.knowledge)
        .unwrap();
    // Снаружи — такая же пара.
    let outer = Falling::new();
    let mut project = scene.project;
    let [boxed, rope] = [outer.boxed, outer.rope].map(|clip| {
        let clip = outer.project.clip(clip).unwrap();
        let shape = clip.shape().unwrap().clone();
        let spec = ClipSpec::shape(shape, range(5.0, 9.0));
        let spec = spec.with_physics(clip.physics().unwrap().clone());
        let track = project.add_track(TrackKind::Text, "");
        project.add_clip(track, spec).unwrap()
    });
    project.tie_together(&Knowledge::default());
    let inside = Place::of(SequenceId::Compound(folded.compound));
    let hook = |rope, boxed, at| EditorCommand::EditPhysics {
        clip: rope,
        edit: PhysicsEdit::Grip {
            end: LineEnd::Start,
            held: Some((boxed, MaskVector::new(0.0, 100.0))),
            seen_at: seconds(at),
        },
    };
    let commands = [
        (Place::MAIN, rope, hook(rope, boxed, 8.0)),
        (inside, scene.rope, hook(scene.rope, scene.boxed, 3.0)),
    ];
    let nothing = Knowledge::default();
    let landed = [(Place::MAIN, 100.0), (inside, 40.0)];
    let both = landed.iter().fold(nothing.clone(), |known, (place, down)| {
        let seen = project.seen_from(*place, &nothing).unwrap();
        known.with_bodies(
            &seen,
            Some(Arc::new(TellsRide(Told::Exact(Some(gone(*down)))))),
        )
    });
    let held = |known: &Knowledge| {
        commands.clone().map(|(place, rope, command)| {
            let mut document = project.clone();
            apply_to(&mut document, place, command, Basis::Final(known)).ok()?;
            let mut clips = document.clips_everywhere();
            let rope = clips.find(|clip| clip.id() == rope).unwrap();
            let grips = rope.physics().unwrap().grips();
            Some(grips[LineEnd::Start as usize].as_ref().unwrap().spot.y)
        })
    };
    let near = |found: Option<f32>, wanted: f32| (found.unwrap() - wanted).abs() < 0.01;
    let [main, inner] = held(&both);
    assert!(near(main, 0.0) && near(inner, 60.0), "{main:?} {inner:?}");
    // За главным монтажом больше никто не следит: его мир отпустили, а другой остался.
    let [main, inner] = held(&both.watching_only(&[inside]));
    assert!(main.is_none() && near(inner, 60.0), "{main:?} {inner:?}");
}

/// Кадр выправлен: сдвинут вправо на десятую его ширины.
#[derive(Debug)]
struct Shifted;

impl essence::Essence for Shifted {
    fn tell(&self, words: &mut essence::Words<'_>) {
        words.word("Shifted");
    }
}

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

impl Falling {
    /// Та же коробка, но она не падает, а прыгает под песню. Отдаёт сцену и файл песни.
    fn pulsing() -> (Self, MediaContentKey) {
        let mut scene = Self::new();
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
            .heard_by(Ear::new(EarSource::Track(music), (20.0, 150.0)));
        let edit = MotionEdit::Add(MotionKind::Cycle(pulse));
        let nothing = Knowledge::default();
        project
            .edit_clip_motion(scene.boxed, edit, &nothing)
            .unwrap();
        project.tie_together(&nothing);
        let file = project.media_source(song).unwrap().content_key();
        (scene, file)
    }

    fn hooked(&self, document: &Project, basis: Basis<'_>) -> Result<Project, CommandError> {
        let mut document = document.clone();
        apply_to(&mut document, Place::MAIN, self.hold_on(), basis).map(|_| document)
    }
}

/// Коробка прыгает под песню, и за неё цепляют верёвку. Пока песню не прослушали, где коробка — неизвестно.
#[test]
fn a_command_waits_for_the_heard_sound() {
    let (scene, file) = Falling::pulsing();
    let nothing = Knowledge::default();
    let refused = scene.hooked(&scene.project, Basis::Final(&nothing));
    assert_eq!(
        refused,
        Err(CommandError::NotReady(vec![Question::Sound(file.into())]))
    );
    let heard = nothing.with_heard(nothing.heard().with(file, Some(Arc::new(Drum))));
    scene
        .hooked(&scene.project, Basis::Final(&heard))
        .expect("песня прослушана");
    // Файл не читается — это тоже ответ.
    let unreadable = nothing.with_heard(nothing.heard().with(file, None));
    scene
        .hooked(&scene.project, Basis::Final(&unreadable))
        .expect("ждать больше нечего");
}

/// Итог команды решают документ и ответы, с которыми её отдали. Что слышали раньше, документ не помнит: снимок до ответа,
/// снимок после него и снимок, который под звуком уже правили, для неё одно и то же.
#[test]
fn a_command_depends_only_on_the_answers_it_was_given() {
    let (scene, file) = Falling::pulsing();
    let nothing = Knowledge::default();
    let heard = nothing.with_heard(nothing.heard().with(file, Some(Arc::new(Drum))));
    let mut controller = EditorController::new(scene.project.clone());
    let before = controller.confirmed_document().clone();
    controller.learn(heard.clone());
    let faded = EditorCommand::EditClipStyle {
        clip: scene.rope,
        edits: vec![StyleEdit::Number(StyleParameter::Opacity, 50.0)],
    };
    let after = controller.confirmed_document().clone();
    controller.apply(Place::MAIN, faded.clone()).unwrap();
    let edited = controller.confirmed_document();
    // Тот же документ, правленый в тишине.
    let mut quiet = scene.project.clone();
    apply_to(&mut quiet, Place::MAIN, faded, Basis::AsShown(&nothing)).unwrap();

    let place = |document: &Project, knowledge: &Knowledge| {
        let hooked = scene.hooked(document, Basis::AsShown(knowledge)).unwrap();
        scene.held_at(&hooked)
    };
    let (loud, silent) = (place(&before, &heard), place(&before, &nothing));
    assert!((loud - silent).abs() > 5.0, "{loud} {silent}");
    for document in [&after, edited, &quiet] {
        assert_eq!(place(document, &heard), loud);
        assert_eq!(place(document, &nothing), silent);
    }
}

/// Коробку в плашке слышно и в другом виде этой плашки, и сколько бы её ни правили, услышанное остаётся в чтениях.
#[test]
fn a_look_moves_to_the_sound_heard_now() {
    let (mut scene, file) = Falling::pulsing();
    let folded = scene
        .project
        .fold_into_compound(
            &[scene.boxed],
            LinkPolicy::PreserveLinks,
            &Knowledge::default(),
        )
        .unwrap();
    let mut controller = EditorController::new(scene.project);
    let inside = Place::of(SequenceId::Compound(folded.compound));
    let look = CompoundEdit::Look {
        compound: folded.compound,
        edit: LookEdit::Add { like: None },
    };
    let look = controller
        .apply(inside, EditorCommand::Compound(look))
        .unwrap();
    let DocumentChange::LookAdded { look } = *look.change() else {
        panic!("{look:?}");
    };
    let dressed = Place {
        look: Some(look),
        ..inside
    };
    let fade = |percent| EditorCommand::EditClipStyle {
        clip: scene.boxed,
        edits: vec![StyleEdit::Number(StyleParameter::Opacity, percent)],
    };
    controller.apply(dressed, fade(50.0)).unwrap();
    // Копия снаружи показывает этот вид. Под удар коробка больше.
    let size = |controller: &EditorController| {
        let document = controller.confirmed_document();
        let heard = controller.knowledge().hear(document);
        let chosen = OutsideValue::Knob(KnobValue::Choice(look));
        let chosen = [(Id::new("look").unwrap(), chosen)];
        let content = heard.stage_of(folded.compound).unwrap();
        let content = content.dressed(&chosen, None);
        let clip = content.clip(scene.boxed).unwrap();
        let poses = clip
            .motions()
            .poses_at(seconds(3.0), clip.duration(), clip.crowd(), |_| 1);
        poses[0].poses[0].scale
    };
    let still = size(&controller);
    let heard = controller.knowledge().heard();
    let heard = heard.with(file, Some(Arc::new(Drum)));
    controller.learn(controller.knowledge().with_heard(heard));
    let loud = size(&controller);
    assert!(loud > still + 5.0, "{loud} {still}");
    // Вид поправили под звуком, а потом песню забыли: коробка снова стоит.
    controller.apply(dressed, fade(40.0)).unwrap();
    assert_eq!(size(&controller), loud);
    controller.learn(Knowledge::default());
    assert_eq!(size(&controller), still);
}

/// Новые ответы служб — не правка: версия, история, сохранность и сам документ прежние.
#[test]
fn learning_is_not_an_edit() {
    let (mut scene, file) = Falling::pulsing();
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
    let (before, document) = (state(&controller), controller.confirmed_document().clone());
    let seen = controller.document().clone();
    let known = controller.knowledge().revision();
    let heard = scene.knowledge.heard().with(file, Some(Arc::new(Drum)));
    controller.learn(scene.knowledge.with_heard(heard));
    assert!(controller.knowledge().revision() > known);
    assert_eq!(state(&controller), before);
    // Ни одна часть документа не скопирована, а видно его уже под звуком.
    assert!(controller.confirmed_document().is_same(&document));
    let own = document.weight_apart(controller.confirmed_document());
    assert_eq!((own.bytes, own.parts.len()), (size_of::<Project>(), 0));
    assert!(!controller.document().is_same(&seen));
    controller.redo().unwrap();
}
