//! Что вправе менять порознь, а о чём спорят: таблица единиц спора из `docs/core/contracts.md` §4, пара за парой.
use super::*;
use crate::{
    editor::{Basis, Prepared},
    model::{
        clip_style::StyleEdit,
        creative::{EffectPlacement, Joint},
        dispute::Unit,
        effect_name::EffectName,
        effects::BuiltInEffect,
        ids::EffectId,
        keyframe::{KeyframeParameter, StyleParameter},
        knowledge::Knowledge,
        mask::{MaskOwner, MaskShape, MaskTemplate},
        project::{
            Clip, ClipFades, Dispute, GapPolicy, LinkPolicy, LookEdit, MaskEdit, MediaPlace,
            NewRow, NewTrackPlace, Place, Reason, Rule, SequenceId, Sides,
        },
        sound_mix::{Balance, Volume},
        text::{FontChange, TextColor, TextInk, TextLayer, TextParameter},
    },
    test_support::transition,
};
use property::KnobValue;

/// Монтаж, в котором есть всё, о чём спорят.
pub(super) struct Scene {
    pub(super) document: Project,
    pub(super) video: ClipId,
    pub(super) next_video: ClipId,
    pub(super) audio: ClipId,
    pub(super) title: ClipId,
    pub(super) other_title: ClipId,
    pub(super) text_track: TrackId,
    pub(super) audio_track: TrackId,
    effects: [EffectId; 2],
    pub(super) markers: [MarkerId; 2],
}

pub(super) fn scene() -> Scene {
    let test = test_document();
    let mut controller = test.controller;
    let video = test.video_clip;
    apply_ok(
        &mut controller,
        EditorCommand::SplitClips {
            clips: vec![video],
            at: seconds(2.0),
            links: LinkPolicy::IgnoreLinks,
        },
    );
    let title = clip_on(controller.document(), test.text_track, 0);
    apply_ok(
        &mut controller,
        EditorCommand::ConnectClip {
            spec: ClipSpec::text("Other", "Other words", range(0.0, 2.0)),
        },
    );
    for kind in [BuiltInEffect::GaussianBlur, BuiltInEffect::Sharpen] {
        let add = EditorCommand::AddClipEffect {
            clip: title,
            kind: kind.into(),
            placement: EffectPlacement::Last,
        };
        apply_ok(&mut controller, add);
    }
    for (at, value) in [(0.0, 5.0), (1.5, 40.0)] {
        apply_ok(
            &mut controller,
            key(title, StyleParameter::Rotation, at, value),
        );
    }
    for at in [5.0, 8.0] {
        apply_ok(
            &mut controller,
            EditorCommand::AddMarker { at: seconds(at) },
        );
    }
    let document = controller.confirmed_document().clone();
    let effects = document.clip(title).unwrap().effects().instances();
    let effects = [effects[0].id(), effects[1].id()];
    let markers = [document.markers()[0].id(), document.markers()[1].id()];
    let texts = document.tracks().iter().flat_map(|track| track.clips());
    let mut texts = texts.filter(|clip| clip.id() != title && clip.text_presentation().is_some());
    let other_title = texts.next().unwrap().id();
    Scene {
        video,
        next_video: clip_on(&document, test.video_track, 1),
        audio: test.audio_clip,
        title,
        other_title,
        text_track: test.text_track,
        audio_track: test.audio_track,
        effects,
        markers,
        document,
    }
}

fn clip_on(document: &Project, track: TrackId, at: usize) -> ClipId {
    document.track(track).unwrap().clips()[at].id()
}

pub(super) fn key(clip: ClipId, parameter: StyleParameter, at: f64, value: f64) -> EditorCommand {
    EditorCommand::SetClipKeyframe {
        clip,
        parameter: parameter.into(),
        at: seconds(at),
        value: KnobValue::Number(value as f32),
    }
}

pub(super) fn turn(clip: ClipId, parameter: StyleParameter, value: f64) -> EditorCommand {
    let edits = vec![StyleEdit::Number(parameter, value)];
    EditorCommand::EditClipStyle { clip, edits }
}

pub(super) fn text(clip: ClipId, edit: TextEdit) -> EditorCommand {
    EditorCommand::EditClipText { clip, edit }
}

fn state(track: TrackId, state: TrackState) -> EditorCommand {
    EditorCommand::SetTrackState { track, state }
}

fn blur(it: &Scene, radius: f32) -> EditorCommand {
    let kind = it.document.clip(it.title).unwrap().effects().instances()[0].kind();
    let knob = kind.knobs()[0].id();
    EditorCommand::SetClipEffectKnobs {
        clip: it.title,
        effect: it.effects[0],
        values: [(knob, KnobValue::Number(radius))].into_iter().collect(),
    }
}

fn new_title(start: f64) -> EditorCommand {
    let spec = ClipSpec::text("New", "New words", range(start, start + 1.0));
    EditorCommand::ConnectClip { spec }
}

const RED: TextColor = TextColor::rgba(255, 0, 0, 255);

type Run = fn(&Scene) -> EditorCommand;
type Named = (&'static str, Run);

/// Правки, каждая из которых занимает своё. Любые две обязаны сойтись.
const INDEPENDENT: [Named; 38] = [
    ("громкость дорожки", |it| {
        state(it.audio_track, TrackState::Volume(Volume::from_db(-6.0)))
    }),
    ("баланс дорожки", |it| {
        state(
            it.audio_track,
            TrackState::Balance(Balance::from_percent(40.0)),
        )
    }),
    ("соло дорожки", |it| {
        state(it.audio_track, TrackState::Solo(true))
    }),
    ("звук дорожки", |it| {
        state(it.audio_track, TrackState::Muted(true))
    }),
    ("видимость дорожки", |it| {
        state(it.text_track, TrackState::Visibility(false))
    }),
    ("замок дорожки", |it| {
        state(it.text_track, TrackState::Lock(true))
    }),
    ("место маркера", |it| {
        EditorCommand::MoveMarker {
            marker: it.markers[0],
            at: seconds(6.0),
        }
    }),
    ("подпись маркера", |it| {
        EditorCommand::RenameMarker {
            marker: it.markers[0],
            name: "Beat".to_owned(),
        }
    }),
    ("другой маркер", |it| {
        EditorCommand::DeleteMarker {
            marker: it.markers[1],
        }
    }),
    ("новый маркер", |_| EditorCommand::AddMarker {
        at: seconds(1.0),
    }),
    ("непрозрачность", |it| {
        turn(it.title, StyleParameter::Opacity, 40.0)
    }),
    ("место в кадре", |it| {
        turn(it.title, StyleParameter::PositionX, 40.0)
    }),
    ("размер клипа", |it| {
        turn(it.title, StyleParameter::Scale, 150.0)
    }),
    ("подрезка", |it| {
        turn(it.title, StyleParameter::CropLeft, 10.0)
    }),
    ("ключ в начале", |it| {
        key(it.title, StyleParameter::Rotation, 0.5, 10.0)
    }),
    ("ключ в конце", |it| {
        key(it.title, StyleParameter::Rotation, 1.0, 90.0)
    }),
    ("прежний ключ", |it| {
        key(it.title, StyleParameter::Rotation, 0.0, 60.0)
    }),
    ("строка", |it| {
        text(it.title, TextEdit::Write("Other name".to_owned()))
    }),
    ("размер букв", |it| {
        text(
            it.title,
            TextEdit::Values(vec![(TextParameter::Size, 90.0)]),
        )
    }),
    ("промежуток букв", |it| {
        text(
            it.title,
            TextEdit::Values(vec![(TextParameter::LetterSpacing, 9.0)]),
        )
    }),
    ("шрифт", |it| {
        text(it.title, TextEdit::Font(FontChange::Weight(700)))
    }),
    ("цвет букв", |it| {
        text(
            it.title,
            TextEdit::Ink {
                ink: TextInk::Fill,
                color: RED,
            },
        )
    }),
    ("обводка", |it| {
        let layer = TextLayer::Outline;
        text(it.title, TextEdit::Switch { layer, on: true })
    }),
    ("место на таймлайне", |it| {
        EditorCommand::TrimClip {
            clip: it.title,
            edge: ClipEdge::End,
            at: seconds(1.75),
        }
    }),
    ("появление", |it| EditorCommand::SetClipFades {
        clip: it.audio,
        fades: ClipFades::new(seconds(0.25), Time::ZERO),
    }),
    ("включён ли клип", |it| {
        EditorCommand::SetClipsEnabled {
            clips: vec![it.title],
            enabled: false,
            links: LinkPolicy::IgnoreLinks,
        }
    }),
    ("родитель", |it| parent(it.title, it.other_title)),
    ("ручка эффекта", |it| blur(it, 17.0)),
    ("включён ли эффект", |it| {
        EditorCommand::SetClipEffectEnabled {
            clip: it.title,
            effect: it.effects[0],
            enabled: false,
        }
    }),
    ("имя эффекта", |it| {
        EditorCommand::RenameClipEffect {
            clip: it.title,
            effect: it.effects[0],
            name: EffectName::new("Soft"),
        }
    }),
    ("порядок эффектов", |it| {
        EditorCommand::MoveClipEffect {
            clip: it.title,
            effect: it.effects[1],
            placement: EffectPlacement::First,
        }
    }),
    ("новый эффект", |it| {
        EditorCommand::AddClipEffect {
            clip: it.title,
            kind: BuiltInEffect::Vignette.into(),
            placement: EffectPlacement::Last,
        }
    }),
    ("ещё один новый эффект", |it| {
        EditorCommand::AddClipEffect {
            clip: it.title,
            kind: BuiltInEffect::Tint.into(),
            placement: EffectPlacement::Last,
        }
    }),
    ("маска", |it| EditorCommand::EditClipMask {
        clip: it.title,
        edit: MaskEdit::Add {
            owner: MaskOwner::Clip,
            template: MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0)),
        },
    }),
    ("новая дорожка с титром", |_| {
        new_title(0.5)
    }),
    ("ещё одна новая дорожка", |_| {
        new_title(0.75)
    }),
    ("общая громкость", |_| {
        settings(SettingsEdit::Master(Volume::from_db(-3.0)))
    }),
    ("переход", |it| EditorCommand::AddTransition {
        joint: Joint::Cut {
            outgoing: it.video,
            incoming: it.next_video,
        },
        duration: seconds(0.5),
        kind: transition("cross_dissolve"),
    }),
];

fn settings(edit: SettingsEdit) -> EditorCommand {
    EditorCommand::EditProjectSettings { edits: vec![edit] }
}

pub(super) fn parent(clip: ClipId, parent: ClipId) -> EditorCommand {
    EditorCommand::Family(FamilyEdit::SetParent {
        clip,
        parent: Some(parent),
        at: Time::ZERO,
    })
}

/// Документ после команды, номера в котором ещё ничьи.
fn after(document: &Project, place: Place, command: EditorCommand) -> Prepared {
    let nothing = Knowledge::default();
    let prepared = Prepared::on(document, place, command.clone(), Basis::AsShown(&nothing));
    let prepared = prepared.unwrap_or_else(|error| panic!("{command:?}: {error:?}"));
    assert_ne!(
        prepared.document(),
        document,
        "{command:?} ничего не меняет"
    );
    prepared
}

/// Сводит две правки, начатые от одного документа, и проверяет, что порядок сторон не важен.
pub(super) fn met(
    document: &Project,
    [one, other]: [(Place, EditorCommand); 2],
) -> Result<Project, Vec<Dispute>> {
    let ours = after(document, one.0, one.1).confirm().unwrap().document;
    let theirs = after(document, other.0, other.1)
        .confirm()
        .unwrap()
        .document;
    let sides = Sides {
        base: document,
        ours: &ours,
        theirs: &theirs,
    };
    let nothing = Knowledge::default();
    let merged = sides.merge(&nothing);
    let swapped = sides.swapped().merge(&nothing);
    match (&merged, &swapped) {
        (Ok(merged), Ok(swapped)) => assert_eq!(merged, swapped, "порядок сторон не важен"),
        (Err(_), Err(_)) => {}
        _ => panic!("одному порядку спор есть, другому нет"),
    }
    merged
}

/// Каждая пара сходится, и итог — тот же, что у двух правок подряд.
#[test]
fn every_pair_of_independent_parts_meets() {
    let scene = scene();
    let here = |command| (Place::MAIN, command);
    for (at, (one, run)) in INDEPENDENT.iter().enumerate() {
        for (other, run_other) in &INDEPENDENT[at + 1..] {
            let pair = [run(&scene), run_other(&scene)];
            let merged = met(&scene.document, pair.map(here));
            let merged = merged.unwrap_or_else(|disputes| panic!("{one} и {other}: {disputes:#?}"));
            for run in [run, run_other] {
                let alone = after(&scene.document, Place::MAIN, run(&scene));
                assert!(
                    carries(&merged, &scene.document, alone.document()),
                    "{one} и {other}: правка пропала"
                );
            }
        }
    }
}

/// Есть ли в `merged` всё, что правка поменяла между `before` и `after`: повторенная поверх, она не спорит и не меняет ничего,
/// кроме созданного.
fn carries(merged: &Project, before: &Project, after: &Project) -> bool {
    let written = |claims: crate::model::dispute::Claims| -> std::collections::BTreeSet<Unit> {
        let written = claims.iter().filter(|one| one.hold.is_write());
        let is_new = |unit: &Unit| unit.part == crate::model::dispute::Part::Whole;
        written
            .map(|one| one.unit)
            .filter(|unit| !is_new(unit))
            .collect()
    };
    let wanted = written(after.claims_since(before));
    let rest = written(merged.claims_since(after));
    wanted.is_disjoint(&rest)
}

/// Две правки, каждая верная сама по себе, а вместе — спор.
const DISPUTED: [(&str, Run, Run); 23] = [
    (
        "одна и та же ручка",
        |it| turn(it.title, StyleParameter::Opacity, 40.0),
        |it| turn(it.title, StyleParameter::Opacity, 60.0),
    ),
    (
        "две оси одного места",
        |it| turn(it.title, StyleParameter::PositionX, 40.0),
        |it| turn(it.title, StyleParameter::PositionY, 40.0),
    ),
    (
        "первый ключ и постоянное значение",
        |it| key(it.title, StyleParameter::Opacity, 1.0, 40.0),
        |it| turn(it.title, StyleParameter::Opacity, 60.0),
    ),
    (
        "остановленная анимация и ключ",
        |it| EditorCommand::StopClipAnimation {
            clip: it.title,
            parameter: StyleParameter::Rotation.into(),
            value: KnobValue::Number(3.0),
        },
        |it| key(it.title, StyleParameter::Rotation, 1.0, 40.0),
    ),
    (
        "ключ перенесли на место, куда поставили другой",
        |it| EditorCommand::MoveClipKeyframes {
            clip: it.title,
            keys: vec![(
                KeyframeParameter::from(StyleParameter::Rotation),
                seconds(1.5),
            )],
            by: crate::model::keyframe::TimeShift::between(seconds(1.5), seconds(1.0)),
        },
        |it| key(it.title, StyleParameter::Rotation, 1.0, 40.0),
    ),
    (
        "тип эффекта и ручка прежнего",
        |it| EditorCommand::SetClipEffectKind {
            clip: it.title,
            effect: it.effects[0],
            kind: BuiltInEffect::Vignette.into(),
        },
        |it| blur(it, 17.0),
    ),
    (
        "убранный эффект и его ручка",
        |it| EditorCommand::RemoveClipEffect {
            clip: it.title,
            effect: it.effects[0],
        },
        |it| blur(it, 17.0),
    ),
    (
        "новая строка и цвет отрезка прежней",
        |it| text(it.title, TextEdit::Write("Sun dog".to_owned())),
        |it| {
            text(
                it.title,
                TextEdit::PartColor {
                    range: 0..3,
                    color: RED,
                },
            )
        },
    ),
    (
        "общий цвет и цвет отрезка",
        |it| {
            text(
                it.title,
                TextEdit::Ink {
                    ink: TextInk::Fill,
                    color: RED,
                },
            )
        },
        |it| {
            text(
                it.title,
                TextEdit::PartColor {
                    range: 0..3,
                    color: RED,
                },
            )
        },
    ),
    (
        "место клипа и его край",
        |it| EditorCommand::MoveClip {
            clip: it.title,
            to_track: it.text_track,
            start: seconds(3.0),
        },
        |it| EditorCommand::TrimClip {
            clip: it.title,
            edge: ClipEdge::End,
            at: seconds(1.0),
        },
    ),
    (
        "удалённый клип и его эффект",
        |it| delete(it.title),
        |it| blur(it, 17.0),
    ),
    (
        "удалённый маркер и его подпись",
        |it| EditorCommand::DeleteMarker {
            marker: it.markers[0],
        },
        |it| EditorCommand::RenameMarker {
            marker: it.markers[0],
            name: "Beat".to_owned(),
        },
    ),
    (
        "два маркера в одном кадре",
        |_| EditorCommand::AddMarker { at: seconds(1.0) },
        |_| EditorCommand::AddMarker {
            at: Time::from_ticks(seconds(1.0).ticks() + 1000),
        },
    ),
    (
        "двое на одном месте слоя",
        |it| EditorCommand::MoveClip {
            clip: it.title,
            to_track: it.text_track,
            start: seconds(5.0),
        },
        |it| EditorCommand::MoveClip {
            clip: it.other_title,
            to_track: it.text_track,
            start: seconds(6.0),
        },
    ),
    (
        "родители по кругу",
        |it| parent(it.title, it.other_title),
        |it| parent(it.other_title, it.title),
    ),
    (
        "переход и разъехавшиеся клипы",
        |it| EditorCommand::AddTransition {
            joint: Joint::Cut {
                outgoing: it.video,
                incoming: it.next_video,
            },
            duration: seconds(0.5),
            kind: transition("cross_dissolve"),
        },
        |it| EditorCommand::TrimClip {
            clip: it.video,
            edge: ClipEdge::End,
            at: seconds(1.0),
        },
    ),
    (
        "связь и клип, ушедший на дорожку пары",
        |it| EditorCommand::LinkClips {
            clips: vec![it.title, it.other_title],
        },
        |it| EditorCommand::MoveClip {
            clip: it.other_title,
            to_track: it.text_track,
            start: seconds(6.0),
        },
    ),
    (
        "разрезанный клип и его ручка",
        |it| EditorCommand::SplitClips {
            clips: vec![it.title],
            at: seconds(1.0),
            links: LinkPolicy::IgnoreLinks,
        },
        |it| turn(it.title, StyleParameter::Opacity, 60.0),
    ),
    (
        "дорожка ушла вместе с последним клипом, а на неё положили другой",
        |it| delete(it.audio),
        |it| {
            let track = it.document.track(it.audio_track).unwrap();
            let sound = track.clips()[0].media_source().unwrap();
            let spec = ClipSpec::media("late", sound, range(8.0, 9.0), Time::ZERO, Speed::NORMAL);
            EditorCommand::InsertMedia {
                spec: spec.with_stream(MediaKind::Audio),
                place: MediaPlace::Track(it.audio_track),
            }
        },
    ),
    (
        "свёрнутый клип и его ручка",
        |it| fold(it.title),
        |it| turn(it.title, StyleParameter::Opacity, 40.0),
    ),
    (
        "свёрнутый клип и его строка",
        |it| fold(it.title),
        |it| text(it.title, TextEdit::Write("Other name".to_owned())),
    ),
    (
        "свёрнутый клип и новый эффект на нём",
        |it| fold(it.title),
        |it| EditorCommand::AddClipEffect {
            clip: it.title,
            kind: BuiltInEffect::Vignette.into(),
            placement: EffectPlacement::Last,
        },
    ),
    (
        "родитель, которого убрали",
        |it| parent(it.title, it.other_title),
        |it| delete(it.other_title),
    ),
];

pub(super) fn fold(clip: ClipId) -> EditorCommand {
    EditorCommand::Compound(CompoundEdit::Fold {
        clips: vec![clip],
        links: LinkPolicy::IgnoreLinks,
        center: None,
    })
}

/// Клип переезжает на новую дорожку над `above`, а прежняя, если он был на ней один, уходит.
pub(super) fn lift(clip: ClipId, above: TrackId, start: f64) -> EditorCommand {
    EditorCommand::MoveToNewTrack(NewRow {
        kind: TrackKind::Text,
        place: NewTrackPlace::Above(above),
        clips: vec![(clip, seconds(start))],
    })
}

fn delete(clip: ClipId) -> EditorCommand {
    EditorCommand::DeleteClips {
        clips: vec![clip],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    }
}

#[test]
fn what_depends_on_each_other_is_disputed() {
    let scene = scene();
    for (told, one, other) in DISPUTED {
        let pair = [one(&scene), other(&scene)].map(|command| (Place::MAIN, command));
        let disputes = met(&scene.document, pair).expect_err(told);
        assert!(!disputes.is_empty(), "{told}: спор должен быть назван");
    }
}

/// Порядок одного и того же стека, переставленного по-разному, не выбрать за людей.
#[test]
fn two_different_orders_are_disputed() {
    let scene = scene();
    let mut controller = Viewer::new(scene.document.clone());
    let third = EditorCommand::AddClipEffect {
        clip: scene.title,
        kind: BuiltInEffect::Vignette.into(),
        placement: EffectPlacement::Last,
    };
    apply_ok(&mut controller, third);
    let lift = |effect| {
        let command = EditorCommand::MoveClipEffect {
            clip: scene.title,
            effect,
            placement: EffectPlacement::First,
        };
        (Place::MAIN, command)
    };
    let document = controller.confirmed_document();
    let third = document.clip(scene.title).unwrap().effects().instances()[2].id();
    let met = met(document, [lift(scene.effects[1]), lift(third)]);
    assert!(met.is_err());
}

/// Спор о нарушенном правиле называет и само правило, и обоих виновных.
#[test]
fn a_broken_rule_names_both_sides() {
    let scene = scene();
    let pair = [
        parent(scene.title, scene.other_title),
        parent(scene.other_title, scene.title),
    ];
    let disputes = met(&scene.document, pair.map(|command| (Place::MAIN, command))).unwrap_err();
    assert!(
        disputes
            .iter()
            .any(|dispute| dispute.reason == Reason::Broken(Rule::TieCircle)),
        "{disputes:?}"
    );
    let clips =
        [scene.title, scene.other_title].map(crate::model::difference::DocumentObject::Clip);
    let named = disputes
        .iter()
        .any(|dispute| [dispute.ours.object, dispute.theirs.object] == clips);
    assert!(named, "{disputes:?}");
}

/// Титр внутри графики с двумя видами: документ, основа и второй вид.
pub(super) fn graphic_with_a_look(scene: &Scene) -> (Project, [Place; 2]) {
    let mut controller = Viewer::new(scene.document.clone());
    apply_ok(&mut controller, fold(scene.title));
    let compound = controller.document().compounds()[0].id();
    let edit = LookEdit::Add { like: None };
    apply_ok(
        &mut controller,
        EditorCommand::Compound(CompoundEdit::Look { compound, edit }),
    );
    let document = controller.confirmed_document().clone();
    let base = Place::of(SequenceId::Compound(compound));
    let look = document.compounds()[0].looks()[1].id();
    let look = Place {
        look: Some(look),
        ..base
    };
    (document, [base, look])
}

/// Правка основы доходит до вида, а своё у вида остаётся.
#[test]
fn a_base_and_a_look_are_edited_apart() {
    let scene = scene();
    let (document, [base, look]) = graphic_with_a_look(&scene);
    let merged = met(
        &document,
        [
            (base, turn(scene.title, StyleParameter::Opacity, 40.0)),
            (look, turn(scene.title, StyleParameter::Scale, 150.0)),
        ],
    )
    .unwrap();
    let seen = |place| -> (f32, f32) {
        let seen = merged.seen_from(place, &Knowledge::default()).unwrap();
        let style: &Clip = seen.clip(scene.title).unwrap();
        (style.style().opacity, style.style().scale)
    };
    assert_eq!(seen(base), (40.0, 100.0));
    assert_eq!(seen(look), (40.0, 150.0), "непрозрачность пришла от основы");
}

/// Две новые дорожки остаются обе, и имена у них разные.
#[test]
fn two_new_tracks_get_different_names() {
    let scene = scene();
    let titles = [new_title(0.5), new_title(0.75)].map(|command| (Place::MAIN, command));
    let merged = met(&scene.document, titles).unwrap();
    assert_eq!(merged.tracks().len(), scene.document.tracks().len() + 2);
    let names: std::collections::BTreeSet<_> =
        merged.tracks().iter().map(|track| track.name()).collect();
    assert_eq!(names.len(), merged.tracks().len(), "{names:?}");
}

/// Каждый унёс с дорожки по клипу: опустевшая дорожка уходит, как ушла бы у одного.
#[test]
fn a_track_emptied_by_two_goes_away() {
    let scene = scene();
    let mut controller = Viewer::new(scene.document.clone());
    let beside = EditorCommand::MoveClip {
        clip: scene.other_title,
        to_track: scene.text_track,
        start: seconds(6.0),
    };
    apply_ok(&mut controller, beside);
    let document = controller.confirmed_document().clone();
    let lift = |clip, start| (Place::MAIN, lift(clip, scene.text_track, start));
    let merged = met(
        &document,
        [lift(scene.title, 0.0), lift(scene.other_title, 6.0)],
    )
    .unwrap();
    assert!(merged.track(scene.text_track).is_none());
    assert_eq!(merged.tracks().len(), document.tracks().len() + 1);
}

/// Один унёс последний клип, а другой тем временем убавил дорожку или положил на неё эффект. Убирать её никто не просил: клип
/// уходит, а она остаётся со своей настройкой.
#[test]
fn a_track_somebody_tuned_outlives_its_last_clip() {
    let scene = scene();
    let quiet = TrackState::Volume(Volume::from_db(-6.0));
    let effect = EditorCommand::ChangeTrackEffects {
        track: scene.audio_track,
        change: crate::model::project::TrackEffectChange::Add(BuiltInEffect::HighPass.into()),
    };
    for tuned in [state(scene.audio_track, quiet), effect] {
        let pair = [delete(scene.audio), tuned.clone()].map(|command| (Place::MAIN, command));
        let merged = met(&scene.document, pair).unwrap();
        assert!(merged.clip(scene.audio).is_none());
        let track = merged.track(scene.audio_track).unwrap();
        let alone = after(&scene.document, Place::MAIN, tuned.clone());
        let alone = alone.document().track(scene.audio_track).unwrap();
        assert!(track.clips().is_empty());
        assert_eq!(track.mix(), alone.mix());
        let count = |track: &crate::model::project::Track| track.effects().instances().len();
        assert_eq!(count(track), count(alone));
        assert_eq!(super::dice::reopened(&merged).as_ref(), Ok(&merged));
    }
}

/// Титр был на дорожке один и переехал: прежняя дорожка ушла сама, новая появилась сама. Всё остальное в титре другой вправе
/// менять, пока он едет.
#[test]
fn a_clip_alone_on_its_track_is_edited_while_it_moves() {
    let scene = scene();
    assert_eq!(
        scene
            .document
            .track(scene.text_track)
            .unwrap()
            .clips()
            .len(),
        1
    );
    let onto_another = EditorCommand::MoveClip {
        clip: scene.title,
        to_track: scene
            .document
            .track_of_clip(scene.other_title)
            .unwrap()
            .id(),
        start: seconds(6.0),
    };
    let edits = [
        turn(scene.title, StyleParameter::Opacity, 40.0),
        key(scene.title, StyleParameter::Rotation, 0.5, 10.0),
        text(scene.title, TextEdit::Write("Other name".to_owned())),
        blur(&scene, 17.0),
    ];
    for away in [onto_another, lift(scene.title, scene.text_track, 6.0)] {
        for edit in &edits {
            let pair = [away.clone(), edit.clone()].map(|command| (Place::MAIN, command));
            let merged = met(&scene.document, pair);
            let merged = merged.unwrap_or_else(|disputes| panic!("{edit:?}: {disputes:?}"));
            assert_eq!(merged.clip(scene.title).unwrap().start(), seconds(6.0));
            assert!(merged.track(scene.text_track).is_none());
            let alone = after(&scene.document, Place::MAIN, edit.clone());
            assert!(carries(&merged, &scene.document, alone.document()));
        }
    }
}
