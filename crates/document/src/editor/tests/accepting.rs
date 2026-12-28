//! Работа из ветки входит в документ: чужая ручная правка цела, спор назван, принятое второй раз не берут.
use super::{
    choosing::{random_work, units_of},
    dice::{Dice, reopened, runs},
    merging::{random_base, written},
    music::{note, place as play},
    pairs::{Scene, key, parent, scene, text, turn},
    *,
};
use crate::{
    editor::{Acceptance, Author, Cause, FamilyEdit, NotAccepted, PhysicsEdit, Signature, Work},
    model::{
        creative::EffectPlacement,
        difference::DocumentObject,
        dispute::{Part, Unit},
        effects::BuiltInEffect,
        ids::EffectId,
        keyframe::StyleParameter,
        knowledge::Knowledge,
        matte::{Matte, MatteReading},
        performance::Repeats,
        physics::{Physics, PhysicsRole},
        project::{
            CannotChoose, Choice, Clip, GapPolicy, LinkPolicy, NewPlay, NoteChange, NoteEdit,
            PatternEdit, Pick, Place, Reason, ShareTarget, Sides, TrackState, Verdict,
        },
        shape::{Shape, ShapeKind},
    },
};
use std::collections::BTreeSet;

pub(super) const ANN: Author = Author::new(1);

/// Документ, в котором правят рукой, и ветка от него.
pub(super) struct Two {
    pub main: EditorController,
    pub base: Project,
    pub branch: EditorController,
}

impl Two {
    pub fn from(document: Project) -> Self {
        let main = EditorController::new(document);
        let sprout = main.sprout(main.revision()).unwrap();
        Self {
            base: sprout.document().clone(),
            branch: sprout.grow(),
            main,
        }
    }

    pub fn scene() -> (Self, Scene) {
        let scene = scene();
        (Self::from(scene.document.clone()), scene)
    }

    pub fn main(&mut self, command: EditorCommand) {
        self.main.apply(Place::MAIN, command).unwrap();
    }

    pub fn branch(&mut self, command: EditorCommand) {
        let by = Signature::of(ANN);
        self.branch.apply_by(&by, Place::MAIN, command).unwrap();
    }

    pub fn prepare(&self, choice: Choice) -> Result<Acceptance, NotAccepted> {
        self.prepare_by(choice, None)
    }

    /// То же, когда споры о частях `prevails` решены в пользу ветки, глядя на нынешнюю главную.
    pub fn prepare_deciding(
        &self,
        choice: Choice,
        prevails: Vec<Pick>,
    ) -> Result<Acceptance, NotAccepted> {
        let seen = self.main.confirmed_document().clone();
        self.prepare_by(choice, Some(Verdict { prevails, seen }))
    }

    pub fn prepare_by(
        &self,
        choice: Choice,
        verdict: Option<Verdict>,
    ) -> Result<Acceptance, NotAccepted> {
        let stand = self.main.standpoint(ANN, self.main.revision()).unwrap();
        stand.accept(&Work {
            base: self.base.clone(),
            head: self.branch.confirmed_document().clone(),
            choice,
            verdict,
        })
    }

    pub fn accept(&mut self, choice: Choice) -> Acceptance {
        let accepted = self.prepare(choice).unwrap();
        self.release(&accepted);
        accepted
    }

    pub fn release(&mut self, accepted: &Acceptance) {
        let by = Signature::of(ANN);
        self.main.publish(accepted.ready.clone(), &by).unwrap();
        self.base = accepted.base.clone();
    }

    pub fn refusal(&self) -> NotAccepted {
        self.prepare(Choice::Everything).unwrap_err()
    }

    /// Части, о которых вышел спор.
    pub fn disputed(&self) -> Vec<(DocumentObject, Part)> {
        match self.refusal() {
            NotAccepted::Conflict(conflict) => {
                let contested = conflict.contested.iter();
                let units = contested.map(|one| (one.proposed.object, one.proposed.part));
                units.collect()
            }
            other => panic!("ждали спора, а вышло {other:?}"),
        }
    }

    pub fn document(&self) -> &Project {
        self.main.confirmed_document()
    }
}

pub(super) fn opacity(document: &Project, clip: ClipId) -> f64 {
    let at = document.clip(clip).unwrap().start();
    let shown = document.clip(clip).unwrap();
    match shown.parameter_at(StyleParameter::Opacity.into(), at) {
        Some(property::KnobValue::Number(value)) => f64::from(value),
        other => panic!("{other:?}"),
    }
}

/// Середину титра и длину графики программа считает по содержимому сама: меняются они и тогда, когда их никто не трогал.
pub(super) fn is_counted(unit: &Unit) -> bool {
    let parts = ["pivot", "length", "place"].map(Part::Named);
    parts.contains(&unit.part) || unit.part == Part::Knob("", crate::model::knobs::POSITION.id())
}

const OPACITY: StyleParameter = StyleParameter::Opacity;
const TURN: StyleParameter = StyleParameter::Rotation;

/// Обе работы на месте, запись истории одна, и её отмена не теряет сделанного рукой.
#[test]
fn an_accepted_work_is_one_step_beside_the_edits_by_hand() {
    let (mut two, it) = Two::scene();
    two.main(turn(it.video, OPACITY, 40.0));
    two.branch(turn(it.title, OPACITY, 70.0));
    two.branch(turn(it.video, TURN, 15.0));
    two.accept(Choice::Everything);
    let accepted = two.document().clone();
    assert_eq!(opacity(&accepted, it.video), 40.0);
    assert_eq!(opacity(&accepted, it.title), 70.0);
    assert_eq!(accepted.clip(it.video).unwrap().style().rotation, 15.0);
    // Рука правит дальше, а принятое снимают одним шагом.
    two.main(turn(it.other_title, OPACITY, 20.0));
    let undone = two.main.undo_by(&Signature::of(ANN)).unwrap();
    assert!(undone.is_restored());
    let after = two.document();
    assert_eq!(opacity(after, it.title), 100.0);
    assert_eq!(after.clip(it.video).unwrap().style().rotation, 0.0);
    assert_eq!(opacity(after, it.video), 40.0);
    assert_eq!(opacity(after, it.other_title), 20.0);
}

/// Одно свойство поменяли оба: назван и объект, и часть, и кто писал, а документ прежний. Остальное берут без него.
#[test]
fn the_same_knob_is_disputed_and_the_rest_is_taken_without_it() {
    let (mut two, it) = Two::scene();
    two.main(turn(it.title, OPACITY, 40.0));
    two.branch(turn(it.title, OPACITY, 70.0));
    two.branch(turn(it.title, TURN, 15.0));
    let NotAccepted::Conflict(conflict) = two.refusal() else {
        panic!("ждали спора");
    };
    let [one] = &conflict.contested[..] else {
        panic!("{conflict:?}");
    };
    assert_eq!(one.proposed.object, DocumentObject::Clip(it.title));
    assert_eq!(one.cause, Cause::Written);
    let shown = [&conflict.base, &conflict.current, &conflict.proposed];
    assert_eq!(shown.map(|it2| opacity(it2, it.title)), [100.0, 40.0, 70.0]);
    let disputed = Pick::Part(one.proposed);
    two.accept(Choice::Except(vec![disputed]));
    assert_eq!(opacity(two.document(), it.title), 40.0);
    assert_eq!(
        two.document().clip(it.title).unwrap().style().rotation,
        15.0
    );
    // Спор остался спором, и больше в ветке ничего нет.
    assert_eq!(two.disputed().len(), 1);
    // Человек сам поставил то же, что в ветке: спорить не о чем.
    two.main(turn(it.title, OPACITY, 70.0));
    let nothing = NotAccepted::Cannot(CannotChoose::Nothing);
    assert_eq!(two.refusal(), nothing);
}

/// Ключи в разных местах сходятся, а один и тот же ключ — спор о нём одном.
#[test]
fn keys_meet_apart_and_are_disputed_in_one_place() {
    let (mut two, it) = Two::scene();
    let both = [
        key(it.video, OPACITY, 0.0, 10.0),
        key(it.video, OPACITY, 1.5, 90.0),
    ];
    for command in both {
        two.main(command);
    }
    let mut two = Two::from(two.document().clone());
    two.main(key(it.video, OPACITY, 0.5, 20.0));
    two.branch(key(it.video, OPACITY, 1.0, 60.0));
    two.accept(Choice::Everything);
    let track = |document: &Project| -> Vec<f64> {
        let clip = document.clip(it.video).unwrap();
        let track = clip.keyframe_track(OPACITY.into()).unwrap();
        track
            .keys()
            .iter()
            .map(|key| key.at.as_secs_f64())
            .collect()
    };
    assert_eq!(track(two.document()), [0.0, 0.5, 1.0, 1.5]);
    two.main(key(it.video, OPACITY, 1.0, 5.0));
    two.branch(key(it.video, OPACITY, 1.0, 65.0));
    let [(object, Part::Key(_, _, at))] = two.disputed()[..] else {
        panic!("{:?}", two.disputed());
    };
    assert_eq!((object, at), (DocumentObject::Clip(it.video), seconds(1.0)));
}

/// Порядок клипов: каждый передвинул своё — сошлись; оба встали на одно место — спор о паре.
#[test]
fn clips_moved_to_one_spot_are_disputed_by_name() {
    let (mut two, it) = Two::scene();
    let lay = |clip, start| EditorCommand::MoveClip {
        clip,
        to_track: it.text_track,
        start: seconds(start),
    };
    two.main(lay(it.title, 8.0));
    two.branch(lay(it.other_title, 12.0));
    two.accept(Choice::Everything);
    let starts = |clip| two.document().clip(clip).unwrap().start().as_secs_f64();
    assert_eq!([it.title, it.other_title].map(starts), [8.0, 12.0]);
    two.main(lay(it.title, 20.0));
    two.branch(lay(it.other_title, 20.5));
    let NotAccepted::Conflict(conflict) = two.refusal() else {
        panic!("ждали спора");
    };
    let cause = &conflict.contested[0].cause;
    assert_eq!(*cause, Cause::Together(Reason::SameSpot));
    let mut named: Vec<_> = conflict
        .contested
        .iter()
        .map(|one| one.proposed.object)
        .collect();
    named.dedup();
    assert_eq!(named, [DocumentObject::Clip(it.other_title)]);
}

/// Цели больше нет: спор назван, и клип из мёртвых не встаёт. Наоборот — тоже.
#[test]
fn a_removed_target_is_disputed_both_ways() {
    let delete = |clip| EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    };
    for is_removed_by_hand in [true, false] {
        let (mut two, it) = Two::scene();
        if is_removed_by_hand {
            two.main(delete(it.title));
            two.branch(turn(it.title, OPACITY, 70.0));
        } else {
            two.main(turn(it.title, OPACITY, 70.0));
            two.branch(delete(it.title));
        }
        let before = two.document().clone();
        let objects: BTreeSet<_> = two
            .disputed()
            .into_iter()
            .map(|(object, _)| object)
            .collect();
        assert!(
            objects.contains(&DocumentObject::Clip(it.title)),
            "{objects:?}"
        );
        assert_eq!(*two.document(), before);
    }
}

/// Общая таблица цвета у файла: её включают на всех клипах сразу. Крутят её разные ручки — спор, соседний эффект — нет.
#[test]
fn a_shared_table_is_one_object_for_both() {
    let (mut two, it) = Two::scene();
    let lut = |name| {
        let table = crate::test_support::lut_named(name);
        crate::model::creative::EffectKind::Lut(LutSettings::new(table, LutInput::Screen))
    };
    two.main(EditorCommand::AddClipEffect {
        clip: it.video,
        kind: lut("look"),
        placement: EffectPlacement::Last,
    });
    let effect = two.document().clip(it.video).unwrap().effects().instances();
    let effect: EffectId = effect.last().unwrap().id();
    two.main(EditorCommand::ShareClipEffect {
        clip: it.video,
        effect,
        target: ShareTarget::Source,
    });
    let mut two = Two::from(two.document().clone());
    let input = |input| EditorCommand::SetClipLutInput {
        clip: it.video,
        effect,
        input,
    };
    two.main(input(LutInput::Log(color::Profile::SLog3)));
    two.branch(input(LutInput::Log(color::Profile::VLog)));
    let named: Vec<_> = two
        .disputed()
        .into_iter()
        .map(|(object, _)| object)
        .collect();
    assert!(named.contains(&DocumentObject::Effect(effect)), "{named:?}");
    // Свой эффект на одном из клипов общей таблице не мешает.
    let (mut two, it) = Two::scene();
    two.main(EditorCommand::AddClipEffect {
        clip: it.video,
        kind: lut("look"),
        placement: EffectPlacement::Last,
    });
    two.branch(EditorCommand::AddClipEffect {
        clip: it.video,
        kind: BuiltInEffect::Sharpen.into(),
        placement: EffectPlacement::Last,
    });
    two.accept(Choice::Everything);
    let clip = two.document().clip(it.video).unwrap();
    assert_eq!(clip.effects().instances().len(), 2);
}

/// Разные ноты одного паттерна сходятся, одна и та же — спор о ноте. Взятая одна нота чужих не тянет.
#[test]
fn notes_of_one_pattern_meet_by_one() {
    let (mut two, _) = Two::scene();
    let plays = NewPlay::Notes {
        notes: vec![note(0, 60.0), note(1, 63.0), note(2, 67.0)],
        length: None,
        repeats: Repeats::Once,
    };
    two.main(play("bell", range(0.0, 4.0), plays));
    let mut two = Two::from(two.document().clone());
    let pattern = two.document().band().patterns().iter().next().unwrap().0;
    let notes = |document: &Project| -> Vec<(crate::model::ids::NoteId, f32)> {
        let pattern = document.band().patterns().get(pattern).unwrap();
        pattern
            .notes()
            .map(|(_, id, note)| (id, note.pitch))
            .collect()
    };
    let known = notes(two.document());
    let tune = |note, pitch| EditorCommand::EditPattern {
        pattern,
        edit: PatternEdit::Notes(vec![NoteEdit::Change {
            note,
            change: NoteChange {
                pitch: Some(pitch),
                ..NoteChange::default()
            },
        }]),
    };
    two.main(tune(known[0].0, 61.0));
    two.branch(tune(known[1].0, 65.0));
    two.branch(tune(known[2].0, 72.0));
    let one = Pick::Object(DocumentObject::Note(known[1].0));
    two.accept(Choice::Only(vec![one]));
    let pitches = |document: &Project| {
        notes(document)
            .into_iter()
            .map(|one| one.1)
            .collect::<Vec<_>>()
    };
    assert_eq!(pitches(two.document()), [61.0, 65.0, 67.0]);
    two.main(tune(known[2].0, 70.0));
    let named: Vec<_> = two
        .disputed()
        .into_iter()
        .map(|(object, _)| object)
        .collect();
    assert_eq!(named, [DocumentObject::Note(known[2].0)]);
}

/// Связь картинки и звука: один её снял, другой двигает клип — сошлись; оба меняют её состав — спор.
#[test]
fn links_are_disputed_by_members() {
    let (mut two, it) = Two::scene();
    two.main(EditorCommand::LinkClips {
        clips: vec![it.next_video, it.audio],
    });
    let mut two = Two::from(two.document().clone());
    let unlink = EditorCommand::UnlinkClips {
        clips: vec![it.next_video],
    };
    two.main(turn(it.audio, StyleParameter::Rotation, 5.0));
    two.branch(unlink.clone());
    two.accept(Choice::Everything);
    let clip = |clip| two.document().clip(clip).unwrap();
    assert_eq!(clip(it.next_video).link(), None);
    let mut two = Two::scene().0;
    two.main(EditorCommand::LinkClips {
        clips: vec![it.next_video, it.audio],
    });
    two.branch(EditorCommand::LinkClips {
        clips: vec![it.title, it.audio],
    });
    let named: Vec<_> = two.disputed();
    let link = Part::Named("link");
    assert!(
        named.contains(&(DocumentObject::Clip(it.audio), link)),
        "{named:?}"
    );
}

/// Физика клипа — одно целое, а у соседа она своя.
#[test]
fn physics_is_disputed_whole_and_meets_on_neighbours() {
    let solid = |clip, role| EditorCommand::EditPhysics {
        clip,
        edit: PhysicsEdit::Add(Box::new(Physics::new(role))),
    };
    let (mut two, it) = Two::scene();
    two.main(solid(it.title, PhysicsRole::Solid));
    two.branch(solid(it.other_title, PhysicsRole::Solid));
    two.accept(Choice::Everything);
    let has = |clip| two.document().clip(clip).unwrap().physics().is_some();
    assert!(has(it.title) && has(it.other_title));
    let (mut two, it) = Two::scene();
    two.main(solid(it.title, PhysicsRole::Solid));
    two.branch(solid(it.title, PhysicsRole::Obstacle));
    assert_eq!(
        two.disputed(),
        [(DocumentObject::Clip(it.title), Part::Named("physics"))]
    );
}

/// Эффект на новом клипе без клипа не живёт: клип назван и берётся вместе с ним. А без клипа не взять и эффекта.
#[test]
fn a_part_brings_what_it_stands_on() {
    let (mut two, _) = Two::scene();
    let spec = ClipSpec::text("Fresh", "Fresh words", range(20.0, 22.0));
    two.branch(EditorCommand::ConnectClip { spec });
    let fresh = units_of(two.branch.confirmed_document(), &two.base);
    let clip = fresh.iter().find_map(|unit| match unit.object {
        DocumentObject::Clip(clip) => Some(clip),
        _ => None,
    });
    let clip = clip.unwrap();
    two.branch(EditorCommand::AddClipEffect {
        clip,
        kind: BuiltInEffect::GaussianBlur.into(),
        placement: EffectPlacement::Last,
    });
    two.branch(text(clip, TextEdit::Write("Other words".to_owned())));
    let document = two.branch.confirmed_document();
    let effect = document.clip(clip).unwrap().effects().instances()[0].id();
    let effect = DocumentObject::Effect(effect);
    let accepted = two
        .prepare(Choice::Only(vec![Pick::Object(effect)]))
        .unwrap();
    let pulled: Vec<_> = accepted.pulled.iter().map(|one| one.unit.object).collect();
    assert!(pulled.contains(&DocumentObject::Clip(clip)), "{pulled:?}");
    let because = accepted.pulled[0].with.map(|unit: Unit| unit.object);
    assert_eq!(because, Some(effect));
    let without = Choice::Except(vec![Pick::Object(DocumentObject::Clip(clip))]);
    let refused = two.prepare(without).unwrap_err();
    assert_eq!(refused, NotAccepted::Cannot(CannotChoose::Nothing));
}

/// Взяли одну маску из новой фигуры. С ней приходит сама фигура, а независимая привязка того же титра остаётся в ветке.
#[test]
fn a_part_brings_only_what_it_cannot_live_without() {
    let (mut two, it) = Two::scene();
    let spec = ClipSpec::shape(Shape::new(ShapeKind::Star), range(0.0, 2.0));
    two.branch(EditorCommand::ConnectClip { spec });
    let shape = units_of(two.branch.confirmed_document(), &two.base).into_iter();
    let mut made = shape.filter_map(|unit| match unit.object {
        DocumentObject::Clip(clip) => Some(clip),
        _ => None,
    });
    let star = made.next().unwrap();
    two.branch(parent(it.title, it.other_title));
    two.branch(EditorCommand::Family(FamilyEdit::SetMatte {
        clip: it.title,
        matte: Some(Matte::new(star, MatteReading::Shape)),
    }));
    let part = |name| Unit {
        object: DocumentObject::Clip(it.title),
        place: Place::MAIN,
        part: Part::Named(name),
    };
    let only = Choice::Only(vec![Pick::Part(part("matte"))]);
    let accepted = two.prepare(only).unwrap();
    let title = accepted.ready.document().clip(it.title).unwrap();
    assert!(title.matte().is_some());
    assert!(title.belonging().is_none(), "{:?}", accepted.pulled);
    let pulled: Vec<_> = accepted.pulled.iter().map(|one| one.unit).collect();
    assert!(!pulled.contains(&part("belonging")), "{pulled:?}");
    let star = DocumentObject::Clip(star);
    assert!(pulled.iter().any(|unit| unit.object == star), "{pulled:?}");
    // И наоборот: отказались от фигуры — маска остаётся с ней, а привязка приходит.
    let except = Choice::Except(vec![Pick::Object(star)]);
    let accepted = two.prepare(except).unwrap();
    let title = accepted.ready.document().clip(it.title).unwrap();
    assert!(title.matte().is_none() && title.belonging().is_some());
}

/// Клип в ветке был на дорожке последним, и дорожка ушла вместе с ним. `tune` — что тем временем сделали с нею рукой.
fn lonely(tune: impl FnOnce(TrackId) -> Option<EditorCommand>) -> (Two, ClipId, TrackId) {
    let (mut two, it) = Two::scene();
    two.branch(EditorCommand::DeleteClips {
        clips: vec![it.title],
        gap: GapPolicy::Keep,
        links: LinkPolicy::PreserveLinks,
    });
    let branch = two.branch.confirmed_document();
    assert!(branch.track(it.text_track).is_none());
    if let Some(command) = tune(it.text_track) {
        two.main(command);
    }
    (two, it.title, it.text_track)
}

/// Дорожку, которая опустела из-за принятого и которую никто не настраивал, убирают вместе с клипом и называют, назвали её в
/// просьбе или нет.
#[test]
fn a_track_emptied_by_the_accepted_goes_and_is_told() {
    let (mut two, title, track) = lonely(|_| None);
    let gone = Pick::Object(DocumentObject::Clip(title));
    let accepted = two.accept(Choice::Only(vec![gone]));
    assert!(two.document().track(track).is_none());
    let named: Vec<_> = accepted.pulled.iter().map(|one| one.unit.object).collect();
    assert_eq!(named, [DocumentObject::Track(track)]);
    assert_eq!(accepted.left, []);
    assert_eq!(reopened(two.document()).as_ref(), Ok(two.document()));
}

/// А настроенная рукой остаётся, пусть и пустая, и об этом тоже сказано. Клип при этом уходит: спорить не о чем.
#[test]
fn a_tuned_track_outlives_its_last_clip_and_is_told() {
    let volume = TrackState::Lock(true);
    let hidden = TrackState::Visibility(false);
    for state in [volume, hidden] {
        let (mut two, title, track) =
            lonely(|track| Some(EditorCommand::SetTrackState { track, state }));
        let accepted = two.accept(Choice::Everything);
        assert!(two.document().clip(title).is_none(), "{state:?}");
        let kept = two.document().track(track).unwrap();
        assert!(kept.clips().is_empty());
        let left: Vec<_> = accepted.left.iter().map(|one| one.unit.object).collect();
        assert_eq!(left, [DocumentObject::Track(track)], "{state:?}");
        assert!(!accepted.taken.contains(&accepted.left[0].unit));
        // Файл её не теряет: правило у открытия то же.
        assert_eq!(reopened(two.document()).as_ref(), Ok(two.document()));
        // И второй раз спрашивать не о чем.
        let again = two.prepare(Choice::Everything).unwrap_err();
        assert_eq!(again, NotAccepted::Cannot(CannotChoose::Nothing));
    }
}

/// Работу взяли в два приёма: сперва убрали с дорожки последний клип, потом положили на неё другой. Спрятанная рукой дорожка
/// всё это время стояла на месте, и спорить о ней не с чем.
#[test]
fn a_tuned_track_takes_the_rest_of_the_work_on_it() {
    let (mut two, it) = Two::scene();
    let track = it.text_track;
    two.branch(EditorCommand::MoveClip {
        clip: it.other_title,
        to_track: track,
        start: seconds(30.0),
    });
    two.branch(EditorCommand::DeleteClips {
        clips: vec![it.title],
        gap: GapPolicy::Keep,
        links: LinkPolicy::PreserveLinks,
    });
    let state = TrackState::Visibility(false);
    two.main(EditorCommand::SetTrackState { track, state });
    let gone = Pick::Object(DocumentObject::Clip(it.title));
    two.accept(Choice::Only(vec![gone]));
    assert!(two.document().track(track).unwrap().clips().is_empty());
    two.accept(Choice::Everything);
    let kept = two.document().track(track).unwrap();
    assert_eq!(kept.clips()[0].id(), it.other_title);
    assert!(!kept.visible());
}

/// Точка пути, которая у двух документов расходится меньше чем на тысячную пикселя: середину титра считали разное число раз.
fn is_rounded(unit: &Unit, documents: [&Project; 2]) -> bool {
    let (DocumentObject::Clip(clip), Part::Key("", knob, at)) = (unit.object, unit.part) else {
        return false;
    };
    let [one, other] = documents.map(|document| {
        let path = document.clip(clip)?.keyframes().path();
        path.track().key_at(at).map(|key| key.value.place())
    });
    let is_near = one.zip(other).is_some_and(|(one, other)| {
        let far = (one.x - other.x).abs().max((one.y - other.y).abs());
        far < 0.001
    });
    knob == crate::model::knobs::POSITION.id() && unit.place == Place::MAIN && is_near
}

/// Чем принятое по частям отличается от принятого сразу, не считая посчитанного программой.
fn told_apart_by_parts(whole: &Project, by_parts: &Project) -> Vec<Unit> {
    // Опустевшая главная дорожка остаётся, даже когда уносить с неё больше нечего.
    let tracks = by_parts.tracks().iter();
    let empty = tracks.filter(|track| track.clips().is_empty());
    let empty: Vec<_> = empty
        .map(|track| DocumentObject::Track(track.id()))
        .collect();
    let apart = written(&whole.claims_since(by_parts)).into_iter();
    apart
        .filter(|unit| !is_counted(unit) && !empty.contains(&unit.object))
        .filter(|unit| !is_rounded(unit, [whole, by_parts]))
        .filter(|unit| !shows_same_knobs(unit, [whole, by_parts]))
        .collect()
}

/// Наружу у графики вынесено одно и то же, пусть и в другом порядке: свои тексты она выносит по мере того, как их встретит.
fn shows_same_knobs(unit: &Unit, documents: [&Project; 2]) -> bool {
    let (DocumentObject::Compound(compound), Part::Named("outside")) = (unit.object, unit.part)
    else {
        return false;
    };
    let [one, other] = documents.map(|document| {
        let known = document.compound(compound).into_iter();
        let knobs = known.flat_map(|graphic| graphic.outside());
        let sockets = knobs.flat_map(|knob| &knob.sockets);
        let mut told: Vec<String> = sockets.map(|socket| format!("{socket:?}")).collect();
        told.sort_unstable();
        told
    });
    one == other
}

/// Копия графики, которую взятая половина сделала другой длины. Разрезать её теперь — разрезать то, что тем временем поменяла
/// рука, а раньше разрез приходился за её край.
fn has_other_length(unit: &Unit, documents: [&Project; 2]) -> bool {
    let DocumentObject::Clip(clip) = unit.object else {
        return false;
    };
    let [was, now] = documents.map(|document| {
        let copy = document.clip(clip).filter(|clip| clip.compound().is_some());
        copy.map(Clip::duration)
    });
    was.is_some() && now.is_some() && was != now
}

fn has_track(document: &Project, object: DocumentObject) -> bool {
    let mut montages = document.sequences();
    montages.any(|(_, montage)| {
        let mut tracks = montage.tracks().iter();
        tracks.any(|track| DocumentObject::Track(track.id()) == object)
    })
}

/// Случайная работа рукой и случайная работа в ветке. Сошлись — итог тот же, что у слияния целиком, хоть берут её за раз,
/// хоть по частям; документ верен и открывается равным, а повторить принятие нечем.
#[test]
fn random_works_meet_whole_and_by_parts() {
    let [met, disputed, asked] = meet_at_random(runs());
    assert!(asked * 100 <= met, "спорят о следствиях: {asked} из {met}");
    assert!(met > 60 && disputed > 5, "{met} и {disputed}");
}

/// Редкие случаи, на которых эта проверка уже падала. 2142 и 3641: половина сменила длину графики, и остаток спорит о ней.
/// 4957: клип взяли в новую графику без копии, которая встала на его место. 5883: ключ места после двух пересчётов середины
/// другой в последнем знаке. 20422: на дорожку, с которой оба унесли по клипу, в ветке положили эффект, и он пропадал молча.
/// 22486: дорожку опустошил и оставил один. 35779: половина опустошила главную дорожку, а такую не убирают.
/// 45840: половина сдвинула середину графики, а остаток её разрезает. 84685: тексты графики вынесены в другом порядке.
/// 121148 и 121985: половина удлинила графику, рука поменяла её копию, а остаток эту копию режет.
#[test]
fn rare_works_meet_without_a_loss() {
    let [met, ..] = meet_at_random([
        2142, 3641, 4957, 5883, 20_422, 22_486, 35_779, 45_840, 84_685, 121_148, 121_985,
    ]);
    assert!(met > 0);
}

/// Сколько работ сошлось, сколько спорит и в скольких о следствиях уже взятого спорит остаток.
fn meet_at_random(runs: impl IntoIterator<Item = u64>) -> [usize; 3] {
    let nothing = Knowledge::default();
    let (mut met, mut disputed, mut asked) = (0, 0, 0);
    for run in runs {
        let mut dice = Dice::new(run + 500_000);
        let document = random_base(&mut dice);
        for step in 0..20 {
            let mut two = Two::from(document.clone());
            let edits = [1 + dice.roll(3), 1 + dice.roll(5)];
            let (ours, one) = random_work(&mut dice, &two.base, edits[0]);
            let (theirs, other) = random_work(&mut dice, &two.base, edits[1]);
            let told = format!("прогон {run}, шаг {step}\nрукой\n{one}\nв ветке\n{other}");
            two.main = EditorController::new(ours.clone());
            two.branch = EditorController::new(theirs.clone());
            let sides = Sides {
                base: &two.base,
                ours: &ours,
                theirs: &theirs,
            };
            let whole = sides.merge(&nothing);
            let accepted = match two.prepare(Choice::Everything) {
                Ok(accepted) => accepted,
                Err(NotAccepted::Cannot(CannotChoose::Nothing)) => continue,
                Err(NotAccepted::Conflict(_)) => {
                    assert!(whole.is_err(), "{told}");
                    disputed += 1;
                    continue;
                }
                Err(error) => panic!("{told}{error:?}"),
            };
            met += 1;
            // Одинаковое у обоих спором не считается, поэтому слияние целиком бывает строже.
            if let Ok(whole) = whole {
                let apart = written(&whole.claims_since(accepted.ready.document()));
                assert_eq!(apart, BTreeSet::new(), "{told}");
            }
            let merged = accepted.ready.document().clone();
            let breaches = merged.breaches_since(&ours);
            assert_eq!(breaches, [], "{told}");
            assert_eq!(reopened(&merged).as_ref(), Ok(&merged), "{told}");
            // По частям: сперва случайная половина, потом остаток.
            let units = units_of(&theirs, &two.base).into_iter();
            let half: Vec<Pick> = units
                .filter(|_| dice.roll(2) == 0)
                .map(Pick::Part)
                .collect();
            if half.is_empty() || two.prepare(Choice::Only(half.clone())).is_err() {
                continue;
            }
            let told = format!("{told}сперва взяли {half:?}\n");
            two.accept(Choice::Only(half));
            let rest = match two.prepare(Choice::Everything) {
                Err(NotAccepted::Conflict(conflict)) => {
                    // Половина уже сменила длину или середину графики или опустошила дорожку, и остаток спорит с этим: длина одна, а
                    // дорожки больше нет. Спор назван, документ прежний, и целиком работа берётся.
                    asked += 1;
                    let is_gone =
                        |object| has_track(&ours, object) && !has_track(two.document(), object);
                    for one in &conflict.contested {
                        let units = [one.proposed, one.current];
                        let is_told = units.iter().any(is_counted)
                            || is_gone(one.current.object)
                            || has_other_length(&one.proposed, [&document, &two.base]);
                        assert!(is_told, "{told}{one:?}");
                    }
                    continue;
                }
                rest => rest,
            };
            match rest {
                Ok(rest) => {
                    let apart = told_apart_by_parts(&merged, rest.ready.document());
                    assert_eq!(apart, [], "{told}");
                }
                Err(NotAccepted::Cannot(CannotChoose::Nothing)) => {}
                Err(error) => panic!("{told}остаток не берётся: {error:?}"),
            }
        }
    }
    [met, disputed, asked]
}
