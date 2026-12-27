//! Виды графики через команды: правка остаётся в своём виде, состав общий, копии выбирают вид снаружи.
use super::*;
use crate::model::knowledge::Knowledge;
use crate::{
    editor::CompoundEdit,
    model::{
        clip_style::StyleEdit,
        ids::CompoundId,
        keyframe::{KeyframeParameter, StyleParameter},
        outside::OutsideValue,
        project::{
            Clip, ClipContent, ClipEdge, GapPolicy, LinkPolicy, LookEdit, OutsideEdit,
            OutsideListEdit, Place, SequenceId,
        },
        shape::{Shape, ShapeEdit, ShapeKind, ShapeKnob},
        text::TextEdit,
        time::TimeRange,
    },
};
use property::{Id, KnobValue};

const LINKS: LinkPolicy = LinkPolicy::PreserveLinks;
const CREAM: KnobValue = KnobValue::Color([0.95, 0.94, 0.9, 1.0]);
const NAVY: KnobValue = KnobValue::Color([0.05, 0.1, 0.3, 1.0]);

/// Плашка с именем: графика на четыре секунды и её копия снаружи.
pub(super) struct Card {
    pub(super) controller: Viewer,
    pub(super) compound: CompoundId,
    copy: ClipId,
    pub(super) plate: ClipId,
    pub(super) name: ClipId,
}

impl Card {
    fn new() -> Self {
        let mut project = Project::new(Default::default());
        let span = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
        let track = project.add_track(TrackKind::Text, "");
        let plate = ClipSpec::shape(Shape::new(ShapeKind::Rectangle), span);
        let plate = project.add_clip(track, plate).unwrap();
        let track = project.add_track(TrackKind::Text, "");
        let name = ClipSpec::text("Name", "Anna", span);
        let name = project.add_clip(track, name).unwrap();
        let folded = project
            .fold_into_compound(&[plate, name], LINKS, &Knowledge::default())
            .unwrap();
        Self {
            controller: Viewer::new(project),
            compound: folded.compound,
            copy: folded.clips[0],
            plate,
            name,
        }
    }

    /// Та же графика, открытая изнутри, со вторым видом. Открыт он.
    pub(super) fn with_two_looks() -> (Self, Id) {
        let mut card = Self::new();
        card.enter();
        let look = card.add_look();
        card.controller.wear_look(Some(look)).unwrap();
        (card, look)
    }

    pub(super) fn enter(&mut self) {
        let inside = SequenceId::Compound(self.compound);
        self.controller.enter_sequence(inside).unwrap();
    }

    fn add_look(&mut self) -> Id {
        self.edit_looks(LookEdit::Add { like: None });
        self.looks().last().unwrap().0
    }

    fn edit_looks(&mut self, edit: LookEdit) {
        let compound = self.compound;
        let edit = CompoundEdit::Look { compound, edit };
        apply_ok(&mut self.controller, EditorCommand::Compound(edit));
    }

    fn looks(&self) -> Vec<(Id, String)> {
        let entry = self.controller.document().compound(self.compound).unwrap();
        let looks = entry.looks().iter();
        looks
            .map(|look| (look.id(), look.name().to_owned()))
            .collect()
    }

    fn paint(&mut self, knob: ShapeKnob, value: KnobValue) {
        let edit = ShapeEdit::Values([(knob.id(), value)].into());
        let clip = self.plate;
        apply_ok(
            &mut self.controller,
            EditorCommand::EditClipShape { clip, edit },
        );
    }

    fn write(&mut self, words: &str) {
        let edit = TextEdit::Write(words.to_owned());
        let clip = self.name;
        apply_ok(
            &mut self.controller,
            EditorCommand::EditClipText { clip, edit },
        );
    }

    /// Что стоит на ручке плашки в открытом виде.
    fn plate_knob(&self, knob: ShapeKnob) -> KnobValue {
        knob_of(self.controller.document(), self.plate, knob)
    }

    /// Копия снаружи показывает вид `look`.
    fn choose(&mut self, look: Id) {
        self.controller.enter_sequence(SequenceId::Root).unwrap();
        let knob = self.outside_knob("Look");
        self.put(knob, OutsideValue::Knob(KnobValue::Choice(look)));
    }

    fn put(&mut self, knob: Id, value: OutsideValue) {
        let edit = OutsideEdit::Put(vec![(knob, value)]);
        let clip = self.copy;
        apply_ok(
            &mut self.controller,
            EditorCommand::EditOutside { clip, edit },
        );
    }

    fn outside_knob(&self, name: &str) -> Id {
        let outside = self.outer().outside().unwrap();
        let mut face = outside.face().iter();
        face.find(|knob| knob.name == name).unwrap().id
    }

    fn outer(&self) -> &Clip {
        self.controller.document().clip(self.copy).unwrap()
    }

    /// Содержимое, каким его рисует движок у этой копии.
    fn drawn(&self, at: f64) -> Project {
        let document = self.controller.document();
        document
            .content_of(self.outer(), seconds(at))
            .unwrap_or_else(|| {
                document
                    .opened_at(SequenceId::Compound(self.compound))
                    .unwrap()
            })
    }
}

fn knob_of(document: &Project, clip: ClipId, knob: ShapeKnob) -> KnobValue {
    let clip = document.clip(clip).unwrap();
    clip.shape().unwrap().constant(knob.id()).unwrap().clone()
}

fn words_of(document: &Project, clip: ClipId) -> String {
    match document.clip(clip).unwrap().content() {
        ClipContent::Text { text } => text.clone(),
        other => panic!("ожидали титр, пришло {other:?}"),
    }
}

#[test]
fn an_edit_stays_in_the_open_look_and_the_base_reaches_all() {
    let (mut card, light) = Card::with_two_looks();
    let usual = card.plate_knob(ShapeKnob::FillColor);
    card.paint(ShapeKnob::FillColor, CREAM);
    assert_eq!(card.plate_knob(ShapeKnob::FillColor), CREAM);
    // Первый вид остался прежним, а его углы доходят до второго.
    card.controller.wear_look(None).unwrap();
    assert_eq!(card.plate_knob(ShapeKnob::FillColor), usual);
    card.paint(ShapeKnob::Corners, 18.0.into());
    card.paint(ShapeKnob::FillColor, NAVY);
    card.controller.wear_look(Some(light)).unwrap();
    assert_eq!(card.plate_knob(ShapeKnob::Corners), 18.0.into());
    assert_eq!(card.plate_knob(ShapeKnob::FillColor), CREAM);
}

/// Вернули ручке значение первого вида — вид её больше не держит.
#[test]
fn a_value_put_back_is_no_longer_own() {
    let (mut card, light) = Card::with_two_looks();
    let usual = card.plate_knob(ShapeKnob::FillColor);
    card.paint(ShapeKnob::FillColor, CREAM);
    card.paint(ShapeKnob::FillColor, usual);
    let entry = card.controller.document().compound(card.compound).unwrap();
    let own = entry.looks().iter().find(|look| look.id() == light);
    assert_eq!(own.unwrap().clips().count(), 0);
}

#[test]
fn a_copy_chooses_the_look_and_its_own_words_lie_on_top() {
    let (mut card, light) = Card::with_two_looks();
    card.paint(ShapeKnob::FillColor, CREAM);
    card.write("Light name");
    let looks = card.looks();
    assert_eq!(looks.len(), 2);
    card.choose(light);
    assert_eq!(
        knob_of(&card.drawn(0.0), card.plate, ShapeKnob::FillColor),
        CREAM
    );
    assert_eq!(words_of(&card.drawn(0.0), card.name), "Light name");
    // Ручка снаружи показывает то, что стоит в этом виде.
    let words = card.outer().outside().unwrap().face()[1].clone();
    assert_eq!(words.home, OutsideValue::Words("Light name".to_owned()));
    card.put(words.id, OutsideValue::Words("Olena".to_owned()));
    assert_eq!(words_of(&card.drawn(0.0), card.name), "Olena");
    card.choose(looks[0].0);
    assert_eq!(words_of(&card.drawn(0.0), card.name), "Olena");
    assert_ne!(
        knob_of(&card.drawn(0.0), card.plate, ShapeKnob::FillColor),
        CREAM
    );
}

/// Вид по ключам: до ключа тёмный, после — светлый. Меняется скачком.
#[test]
fn a_look_can_be_keyed() {
    let (mut card, light) = Card::with_two_looks();
    card.paint(ShapeKnob::FillColor, CREAM);
    let first = card.looks()[0].0;
    card.controller.enter_sequence(SequenceId::Root).unwrap();
    let parameter = KeyframeParameter::Outside(card.outside_knob("Look"));
    for (at, look) in [(0.0, first), (2.0, light)] {
        let command = EditorCommand::SetClipKeyframe {
            clip: card.copy,
            parameter,
            at: seconds(at),
            value: KnobValue::Choice(look),
        };
        apply_ok(&mut card.controller, command);
    }
    let shown = |at| knob_of(&card.drawn(at), card.plate, ShapeKnob::FillColor);
    assert_ne!(shown(1.9), CREAM);
    assert_eq!(shown(2.1), CREAM);
}

/// Разрез в светлом виде режет оба, и каждая половина остаётся в своём виде прежней.
#[test]
fn a_cut_is_made_in_every_look() {
    let (mut card, light) = Card::with_two_looks();
    card.paint(ShapeKnob::FillColor, CREAM);
    let split = EditorCommand::SplitClips {
        clips: vec![card.plate],
        at: seconds(1.5),
        links: LINKS,
    };
    apply_ok(&mut card.controller, split);
    let halves = |card: &Card| -> Vec<(ClipId, KnobValue)> {
        let tracks = card.controller.document().tracks().iter();
        let shapes = tracks
            .flat_map(|track| track.clips())
            .filter(|clip| clip.shape().is_some());
        let color = |clip: &Clip| {
            clip.shape()
                .unwrap()
                .constant(ShapeKnob::FillColor.id())
                .cloned()
        };
        shapes
            .map(|clip| (clip.id(), color(clip).unwrap()))
            .collect()
    };
    let seen = halves(&card);
    assert_eq!(seen.len(), 2);
    assert!(seen.iter().all(|(_, color)| *color == CREAM));
    card.controller.wear_look(None).unwrap();
    let base = halves(&card);
    assert_eq!(base.len(), 2);
    assert!(base.iter().all(|(_, color)| *color != CREAM));
    assert_eq!(base[1].0, seen[1].0, "у половины один номер во всех видах");
    card.controller.undo().unwrap();
    assert_eq!(halves(&card).len(), 1);
    assert_eq!(card.controller.document().place().look, Some(light));
}

/// Новый клип появляется во всех видах, а спрятать его можно в одном.
#[test]
fn a_clip_is_added_everywhere_and_hidden_in_one() {
    let (mut card, light) = Card::with_two_looks();
    let span = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
    let star = ClipSpec::shape(Shape::new(ShapeKind::Star), span);
    apply_ok(
        &mut card.controller,
        EditorCommand::ConnectClip { spec: star },
    );
    let star = |card: &Card| {
        let document = card.controller.document();
        let mut clips = document.tracks().iter().flat_map(|track| track.clips());
        let star = clips.find(|clip| clip.shape().is_some_and(|it| it.kind() == ShapeKind::Star));
        star.map(|clip| (clip.id(), clip.enabled())).unwrap()
    };
    let hide = EditorCommand::SetClipsEnabled {
        clips: vec![star(&card).0],
        enabled: false,
        links: LINKS,
    };
    apply_ok(&mut card.controller, hide);
    assert!(!star(&card).1);
    card.controller.wear_look(None).unwrap();
    assert!(star(&card).1);
    card.controller.wear_look(Some(light)).unwrap();
    assert!(!star(&card).1);
}

/// Убрали первый вид: содержимым стал второй, третий остался таким, каким был.
#[test]
fn removing_the_first_look_keeps_the_others() {
    let (mut card, light) = Card::with_two_looks();
    card.paint(ShapeKnob::FillColor, CREAM);
    let third = card.add_look();
    card.controller.wear_look(Some(third)).unwrap();
    card.paint(ShapeKnob::Corners, 40.0.into());
    let first = card.looks()[0].0;
    let usual = card.plate_knob(ShapeKnob::FillColor);
    card.edit_looks(LookEdit::Remove(first));
    assert_eq!(card.looks().len(), 2);
    let seen = |card: &mut Card, look| {
        card.controller.wear_look(Some(look)).unwrap();
        [ShapeKnob::FillColor, ShapeKnob::Corners].map(|knob| card.plate_knob(knob))
    };
    assert_eq!(seen(&mut card, light), [CREAM, 0.0.into()]);
    assert_eq!(seen(&mut card, third), [usual, 40.0.into()]);
}

/// Убрали вид, который показывала копия: она показывает первый и не помнит лишнего.
#[test]
fn a_copy_of_a_removed_look_returns_to_the_first() {
    let (mut card, light) = Card::with_two_looks();
    card.paint(ShapeKnob::FillColor, CREAM);
    let _third = card.add_look();
    card.choose(light);
    card.edit_looks(LookEdit::Remove(light));
    assert_eq!(card.outer().outside().unwrap().changed(), 0);
    assert_ne!(
        knob_of(&card.drawn(0.0), card.plate, ShapeKnob::FillColor),
        CREAM
    );
    // Остался один вид — выбирать не из чего.
    let last = card.looks()[1].0;
    card.edit_looks(LookEdit::Remove(last));
    assert!(card.looks().is_empty());
    let outside = card.outer().outside().unwrap();
    assert!(outside.face().iter().all(|knob| knob.name != "Look"));
}

#[test]
fn an_independent_copy_takes_the_looks_along() {
    let (mut card, light) = Card::with_two_looks();
    card.paint(ShapeKnob::FillColor, CREAM);
    card.controller.enter_sequence(SequenceId::Root).unwrap();
    let paste = {
        let document = card.controller.document();
        document.copy_clip_fragment(&[card.copy]).unwrap()
    };
    let paste = EditorCommand::PasteClipFragment {
        fragment: paste,
        at: seconds(5.0),
        links: LINKS,
    };
    apply_ok(&mut card.controller, paste);
    let detach = CompoundEdit::MakeIndependent { clip: card.copy };
    apply_ok(&mut card.controller, EditorCommand::Compound(detach));
    card.compound = card.outer().compound().unwrap();
    assert_eq!(card.looks().len(), 2);
    let inside = card.drawn(0.0);
    let plate = inside.tracks().iter().flat_map(|track| track.clips());
    card.plate = plate
        .filter(|clip| clip.shape().is_some())
        .map(Clip::id)
        .next()
        .unwrap();
    card.choose(light);
    assert_eq!(
        knob_of(&card.drawn(0.0), card.plate, ShapeKnob::FillColor),
        CREAM
    );
    // Основа по-прежнему доходит до вида.
    card.enter();
    card.paint(ShapeKnob::Corners, 9.0.into());
    card.controller.wear_look(Some(light)).unwrap();
    assert_eq!(card.plate_knob(ShapeKnob::Corners), 9.0.into());
    assert_eq!(card.plate_knob(ShapeKnob::FillColor), CREAM);
}

/// Протяжка ползунка в виде: пока рука тянет, видно новое, отмена возвращает прежнее в том же виде.
#[test]
fn a_drag_inside_a_look_is_one_undo() {
    let (mut card, light) = Card::with_two_looks();
    card.controller.begin_gesture().unwrap();
    for corners in [5.0, 10.0, 20.0] {
        let edit = ShapeEdit::Values([(ShapeKnob::Corners.id(), corners.into())].into());
        let clip = card.plate;
        let command = EditorCommand::EditClipShape { clip, edit };
        card.controller.preview(command).unwrap();
        assert_eq!(card.plate_knob(ShapeKnob::Corners), corners.into());
        let before = card.controller.document_before_preview();
        assert_eq!(knob_of(before, clip, ShapeKnob::Corners), 0.0.into());
    }
    card.controller.commit_gesture();
    card.controller.wear_look(None).unwrap();
    assert_eq!(card.plate_knob(ShapeKnob::Corners), 0.0.into());
    card.controller.undo().unwrap();
    assert_eq!(card.controller.document().place().look, Some(light));
    assert_eq!(card.plate_knob(ShapeKnob::Corners), 0.0.into());
    card.controller.redo().unwrap();
    assert_eq!(card.plate_knob(ShapeKnob::Corners), 20.0.into());
}

/// Клипы, у которых в виде своё, в новую графику не свернуть: оно бы пропало.
#[test]
fn clips_with_own_values_are_not_folded_away() {
    let (mut card, _) = Card::with_two_looks();
    let fold = |card: &Card| {
        EditorCommand::Compound(CompoundEdit::Fold {
            clips: vec![card.plate, card.name],
            links: LINKS,
            center: None,
        })
    };
    card.paint(ShapeKnob::FillColor, CREAM);
    let refused = card.controller.apply(fold(&card));
    assert_eq!(
        refused.unwrap_err(),
        CommandError::Clip(ClipOpError::LooksDiffer)
    );
    card.controller.undo().unwrap();
    let fold = fold(&card);
    apply_ok(&mut card.controller, fold);
}

/// Ручка, вынесенная наружу, правится и в копии со вторым видом.
#[test]
fn an_exposed_knob_starts_from_the_look() {
    let (mut card, light) = Card::with_two_looks();
    let opacity = KeyframeParameter::Style(StyleParameter::Opacity);
    let mut style = card
        .controller
        .document()
        .clip(card.plate)
        .unwrap()
        .style()
        .clone();
    style.opacity = 40.0;
    let (clip, compound) = (card.plate, card.compound);
    apply_ok(
        &mut card.controller,
        EditorCommand::SetClipStyle { clip, style },
    );
    let show = OutsideListEdit::Show(crate::model::outside::Socket {
        clip,
        what: crate::model::outside::OutsideWhat::Knob(opacity),
    });
    apply_ok(
        &mut card.controller,
        EditorCommand::EditOutsideList {
            compound,
            edit: show,
        },
    );
    card.choose(light);
    let face = card.outer().outside().unwrap().face();
    let homes: Vec<_> = face.iter().map(|knob| knob.home.clone()).collect();
    assert!(
        homes.contains(&OutsideValue::Knob(40.0.into())),
        "{homes:?}"
    );
}

/// Всё своё у клипа снимается одной правкой.
#[test]
fn a_clip_can_forget_everything_of_its_own() {
    let (mut card, look) = Card::with_two_looks();
    let usual = card.plate_knob(ShapeKnob::FillColor);
    card.paint(ShapeKnob::FillColor, CREAM);
    card.paint(ShapeKnob::Corners, 30.0.into());
    card.edit_looks(LookEdit::Forget {
        look,
        clips: vec![card.plate],
    });
    assert_eq!(card.plate_knob(ShapeKnob::FillColor), usual);
    assert_eq!(card.plate_knob(ShapeKnob::Corners), 0.0.into());
}

/// Плашка внутри другой графики, а у той второй вид: в нём плашка полупрозрачна.
struct Nested {
    card: Card,
    inner: CompoundId,
    outer: CompoundId,
    light: Id,
}

impl Nested {
    fn new() -> Self {
        let mut card = Card::new();
        let fold = CompoundEdit::Fold {
            clips: vec![card.copy],
            links: LINKS,
            center: None,
        };
        let folded = apply_ok(&mut card.controller, EditorCommand::Compound(fold));
        let DocumentChange::CompoundFolded { clips, .. } = folded else {
            panic!("{folded:?}");
        };
        let document = card.controller.document();
        let outer = document.clip(clips[0]).unwrap().compound().unwrap();
        let mut nested = Self {
            inner: card.compound,
            card: Card {
                compound: outer,
                ..card
            },
            outer,
            light: Id::new("nobody").unwrap(),
        };
        nested.card.enter();
        nested.light = nested.card.add_look();
        nested.go_to(Some(nested.light));
        nested.fade(50.0);
        nested
    }

    fn go_to(&mut self, look: Option<Id>) {
        let sequence = SequenceId::Compound(self.outer);
        let place = Place {
            look,
            ..Place::of(sequence)
        };
        self.card.controller.go_to(place).unwrap();
    }

    fn fade(&mut self, percent: f64) {
        let command = EditorCommand::EditClipStyle {
            clip: self.card.copy,
            edits: vec![StyleEdit::Number(StyleParameter::Opacity, percent)],
        };
        apply_ok(&mut self.card.controller, command);
    }

    /// Правка внутри плашки, где бы ни стоял взгляд.
    fn inside(&mut self, command: EditorCommand) {
        let place = Place::of(SequenceId::Compound(self.inner));
        let viewer = &mut self.card.controller;
        viewer.editor_mut().apply(place, command).unwrap();
        viewer.look_again();
    }

    /// Длина плашки во внешней графике, какой её показывает копия с видом `look`.
    fn shown_length(&self, look: Option<Id>) -> Time {
        let document = self.card.controller.confirmed_document();
        let knob = Id::new("look").unwrap();
        let chosen = look.map(|look| (knob, OutsideValue::Knob(KnobValue::Choice(look))));
        let chosen: Vec<_> = chosen.into_iter().collect();
        let stage = document.stage_of(self.outer).unwrap();
        let shown = stage.dressed(&chosen, None);
        shown.clip(self.card.copy).unwrap().duration()
    }

    /// Открытый заново проект тот же самый: ничто не ждёт следующей правки или чтения файла.
    fn is_whole(&self) -> bool {
        let document = self.card.controller.confirmed_document();
        let file = crate::project_file::encode(document).unwrap();
        crate::project_file::decode(&file).unwrap() == *document
    }
}

/// Содержимое стало короче, и ключи за его концом ушли у копии одинаково во всех видах.
#[test]
fn a_look_loses_the_same_keys_as_the_base() {
    let mut nested = Nested::new();
    let turn = KeyframeParameter::Style(StyleParameter::Rotation);
    nested.go_to(None);
    for (at, value) in [(0.0, 0.0), (3.5, 70.0)] {
        let command = EditorCommand::SetClipKeyframe {
            clip: nested.card.copy,
            parameter: turn,
            at: seconds(at),
            value: value.into(),
        };
        apply_ok(&mut nested.card.controller, command);
    }
    let copies = |nested: &Nested| {
        let document = nested.card.controller.confirmed_document();
        let base = document.clips_everywhere().chain(document.look_clips());
        let own = base.filter(|clip| clip.id() == nested.card.copy);
        let keys = |clip: &Clip| {
            let keys = clip.keyframe_track(turn).unwrap().keys().into_iter();
            keys.map(|key| (key.at, key.value)).collect::<Vec<_>>()
        };
        own.map(keys).collect::<Vec<_>>()
    };
    let before = copies(&nested);
    for clip in [nested.card.name, nested.card.plate] {
        nested.inside(cut_to(clip, 2.0));
    }
    let after = copies(&nested);
    assert_eq!((after.len(), after[0] == after[1]), (2, true));
    assert_ne!(after, before);
}

fn cut_to(clip: ClipId, length: f64) -> EditorCommand {
    EditorCommand::TrimClip {
        clip,
        edge: ClipEdge::End,
        at: seconds(length),
    }
}

/// Титр внутри плашки стал длиннее, и плашка идёт дольше во всех видах внешней графики сразу, а не после следующей
/// правки.
#[test]
fn a_look_follows_the_length_of_a_nested_graphic() {
    let mut nested = Nested::new();
    let light = nested.light;
    assert_eq!(nested.shown_length(Some(light)), seconds(4.0));
    for length in [10.0, 3.0] {
        for clip in [nested.card.name, nested.card.plate] {
            nested.inside(cut_to(clip, length));
        }
        for look in [None, Some(light)] {
            assert_eq!(nested.shown_length(look), seconds(length), "{look:?}");
        }
        assert!(nested.is_whole());
    }
}

/// Имя внутри плашки удалили: внешняя графика больше не предлагает его поменять, хотя во втором виде плашка своя.
#[test]
fn a_knob_leaves_every_look_with_its_source() {
    for is_faded in [true, false] {
        let mut nested = Nested::new();
        if !is_faded {
            nested.fade(100.0);
        }
        // Во втором виде имя другое. Без него и без прозрачности плашка станет такой же, как в первом.
        let knob = nested.card.outside_knob("Anna");
        nested
            .card
            .put(knob, OutsideValue::Words("Boris".to_owned()));
        let offered = |nested: &Nested| {
            let document = nested.card.controller.confirmed_document();
            document.compound(nested.outer).unwrap().outside().len()
        };
        assert_eq!(offered(&nested), 1);
        nested.inside(EditorCommand::DeleteClips {
            clips: vec![nested.card.name],
            gap: GapPolicy::Keep,
            links: LINKS,
        });
        assert_eq!(offered(&nested), 0, "полупрозрачна: {is_faded}");
        let document = nested.card.controller.confirmed_document();
        assert_eq!(document.look_clips().count(), usize::from(is_faded));
        assert!(nested.is_whole());
    }
}
