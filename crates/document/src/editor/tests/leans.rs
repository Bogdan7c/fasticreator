//! Правки, у которых нет ни одной общей записи: одна меняет то, на что другая лишь опирается. Порознь их не свести, и на каждую
//! пару здесь есть то, ради чего опора названа (`difference/leans.rs`, `dispute.rs`).
use super::{
    merging::edited,
    pairs::{Scene, graphic_with_a_look, key, met, scene, text, turn},
    *,
};
use crate::{
    editor::{CompoundEdit, CopiesEdit},
    model::{
        copies::CopiesKnob,
        creative::{EffectPlacement, Joint},
        dispute::{Part, Unit},
        effects::BuiltInEffect,
        ids::CompoundId,
        keyframe::{Bend, KeyframeParameter, StyleParameter},
        mask::MaskVector,
        project::{ClipPace, GapPolicy, LinkPolicy, LookEdit, Place, Reason, SequenceId},
        text::{TextColor, TextParameter},
    },
    test_support::transition,
};
use property::KnobValue;

const RED: TextColor = TextColor::rgba(255, 0, 0, 255);

/// Две правки спорят о занятой части, и чья названа первой, не важно. Нарушенное правило поймало бы иные из них и само, но
/// назвало бы последствие, а не то, о чём двое не договорились.
fn disputed(document: &Project, told: &str, edits: [(Place, EditorCommand); 2]) {
    let disputes = met(document, edits).expect_err(told);
    let is_told = disputes.iter().any(|one| one.reason == Reason::SamePart);
    assert!(is_told, "{told}: {disputes:?}");
}

fn at_main(edits: [EditorCommand; 2]) -> [(Place, EditorCommand); 2] {
    edits.map(|edit| (Place::MAIN, edit))
}

/// Графика с двумя видами, её основа и второй вид.
struct Graphic {
    scene: Scene,
    document: Project,
    compound: CompoundId,
    base: Place,
    look: Place,
}

fn graphic() -> Graphic {
    let scene = scene();
    let (document, [base, look]) = graphic_with_a_look(&scene);
    let SequenceId::Compound(compound) = base.sequence else {
        unreachable!("графику только что собрали")
    };
    Graphic {
        scene,
        document,
        compound,
        base,
        look,
    }
}

/// Связь — это весь её состав: добавить в неё третьего, пока другой её разрывает, порознь нельзя.
#[test]
fn a_link_is_one_thing_for_all_its_clips() {
    let scene = scene();
    let titles = [scene.title, scene.other_title];
    let link = |clips: &[ClipId]| EditorCommand::LinkClips {
        clips: clips.to_vec(),
    };
    let linked = edited(&scene.document, Place::MAIN, link(&titles)).unwrap();
    let all = [&titles[..], &[scene.audio]].concat();
    let apart = EditorCommand::UnlinkClips {
        clips: vec![scene.title],
    };
    let edits = [link(&all), apart].map(|edit| (Place::MAIN, edit));
    let disputes = met(&linked, edits).unwrap_err();
    let is_link = |unit: Unit| unit.part == Part::Named("link");
    assert!(
        disputes
            .iter()
            .any(|one| is_link(one.ours) || is_link(one.theirs))
    );
    // Из троих вышли двое, каждый сам по себе: третий остался бы связан ни с кем.
    let three = edited(&linked, Place::MAIN, link(&all)).unwrap();
    let apart = titles.map(|clip| {
        (
            Place::MAIN,
            EditorCommand::UnlinkClips { clips: vec![clip] },
        )
    });
    disputed(&three, "двое вышли из одной связи", apart);
    // А двигать связанный клип по его дорожке связь другого не мешает.
    let moved = EditorCommand::MoveClip {
        clip: scene.audio,
        to_track: scene.audio_track,
        start: seconds(1.0),
    };
    let edits = [link(&all), moved].map(|edit| (Place::MAIN, edit));
    let merged = met(&linked, edits).unwrap();
    let audio = merged.clip(scene.audio).unwrap();
    assert_eq!(audio.start(), seconds(1.0));
    assert_eq!(audio.link(), merged.clip(scene.title).unwrap().link());
}

/// Ручки эффекта подобраны друг к другу, и по одной их не сводят.
#[test]
fn two_knobs_of_one_effect_are_one_choice() {
    let scene = scene();
    let add = EditorCommand::AddClipEffect {
        clip: scene.title,
        kind: BuiltInEffect::Vignette.into(),
        placement: EffectPlacement::Last,
    };
    let document = edited(&scene.document, Place::MAIN, add).unwrap();
    let effects = document.clip(scene.title).unwrap().effects().instances();
    let vignette = effects.last().unwrap();
    let [one, other] = [0, 1].map(|at| {
        let knob = &vignette.kind().knobs()[at];
        let value = knob.default().number().unwrap() * 0.5 + 0.1;
        EditorCommand::SetClipEffectKnobs {
            clip: scene.title,
            effect: vignette.id(),
            values: [(knob.id(), KnobValue::Number(value))].into(),
        }
    });
    disputed(&document, "две ручки одного эффекта", at_main([one, other]));
}

/// Копии убрали, а другой тем временем менял их ручку или ставил в них зону: его правке стало не на чем стоять.
#[test]
fn what_is_set_in_copies_needs_the_copies() {
    let scene = scene();
    let copies = |edit| EditorCommand::EditCopies {
        clip: scene.title,
        edit,
    };
    let add = copies(CopiesEdit::Add(Box::default()));
    let document = edited(&scene.document, Place::MAIN, add).unwrap();
    let seed = CopiesKnob::Seed.knob().id();
    let place = MaskVector::ZERO;
    let others = [
        CopiesEdit::Values([(seed, 7.0.into())].into()),
        CopiesEdit::AddZone {
            place,
            radius: 40.0,
        },
    ];
    for other in others {
        let told = format!("убранные копии и {other:?}");
        let edits = [copies(CopiesEdit::Remove), copies(other)];
        disputed(&document, &told, at_main(edits));
    }
}

/// Место клипа — одна единица вместе с соседними стыками: переход ставили к клипу, какой он был.
#[test]
fn a_transition_stands_on_the_place_of_both_clips() {
    let scene = scene();
    let add = EditorCommand::AddTransition {
        joint: Joint::Cut {
            outgoing: scene.video,
            incoming: scene.next_video,
        },
        duration: seconds(0.5),
        kind: transition("cross_dissolve"),
    };
    let trim = EditorCommand::TrimClip {
        clip: scene.video,
        edge: ClipEdge::Start,
        at: seconds(0.25),
    };
    disputed(
        &scene.document,
        "переход и другой край его клипа",
        at_main([add, trim]),
    );
}

/// Виды помнят отличия от первого. Первый убрали, первым стал другой — и новый вид, такой же, как прежний первый, показал бы
/// не то, что его автор видел.
#[test]
fn a_new_look_stands_on_the_first_one() {
    let it = graphic();
    let compound = it.compound;
    let fade = turn(it.scene.title, StyleParameter::Opacity, 40.0);
    let document = edited(&it.document, it.look, fade).unwrap();
    let first = document.compounds()[0].looks()[0].id();
    let edit = |edit| EditorCommand::Compound(CompoundEdit::Look { compound, edit });
    let edits = [
        edit(LookEdit::Add { like: Some(first) }),
        edit(LookEdit::Remove(first)),
    ];
    disputed(&document, "новый вид и убранный первый", at_main(edits));
}

/// Ещё одну копию графики поставили по прежней длине, а содержимое тем временем выросло.
#[test]
fn a_copy_of_a_graphic_stands_on_its_length() {
    let it = graphic();
    let copy = {
        let compound = it.document.compound(it.compound).unwrap();
        let spec = ClipSpec::compound(compound, seconds(20.0)).unwrap();
        (Place::MAIN, EditorCommand::ConnectClip { spec })
    };
    let end = it.document.compound(it.compound).unwrap().length();
    let title = ClipSpec::text("Late", "Late", TimeRange::new(end, seconds(12.0)).unwrap());
    let longer = (it.base, EditorCommand::ConnectClip { spec: title });
    disputed(
        &it.document,
        "копия графики и её новая длина",
        [copy, longer],
    );
}

/// Отрезок покрасили в виде графики, а строка у него от основы, и её переписали.
#[test]
fn a_part_in_a_look_stands_on_the_letters_of_the_base() {
    let it = graphic();
    let title = it.scene.title;
    let paint = TextEdit::PartColor {
        range: 0..3,
        color: RED,
    };
    let edits = [
        (it.look, text(title, paint)),
        (it.base, text(title, TextEdit::Write("Sun dog".to_owned()))),
    ];
    disputed(&it.document, "отрезок в виде и строка основы", edits);
}

/// Ключ отсчитан от левого края клипа. Начало обрезали или клип ускорили — и на прежнем числе уже другой кадр.
#[test]
fn a_key_stands_on_its_frame() {
    let scene = scene();
    let title = scene.title;
    let effect = scene.document.clip(title).unwrap().effects().instances()[0].clone();
    let effect_key = EditorCommand::SetClipKeyframe {
        clip: title,
        parameter: KeyframeParameter::Effect {
            effect: effect.id(),
            key: effect.kind().knobs()[0].id(),
        },
        at: seconds(1.0),
        value: 9.0.into(),
    };
    let size = EditorCommand::SetClipKeyframe {
        clip: title,
        parameter: KeyframeParameter::Text(TextParameter::Size),
        at: seconds(1.0),
        value: 90.0.into(),
    };
    let point = |clip| EditorCommand::SetClipPathPoint {
        clip,
        at: seconds(1.0),
        place: MaskVector::new(40.0, 0.0),
        bend: Bend::default(),
    };
    let trim = |clip, edge, at| EditorCommand::TrimClip {
        clip,
        edge,
        at: seconds(at),
    };
    let start = trim(title, ClipEdge::Start, 0.75);
    let opacity = |clip| key(clip, StyleParameter::Opacity, 1.0, 40.0);
    for timed in [opacity(title), effect_key, size, point(title)] {
        let told = format!("обрезанное начало и {timed:?}");
        disputed(
            &scene.document,
            &told,
            at_main([start.clone(), timed.clone()]),
        );
        // Правый край и перенос отсчёта не меняют.
        let along = EditorCommand::MoveClip {
            clip: title,
            to_track: scene.document.track_of_clip(title).unwrap().id(),
            start: seconds(3.0),
        };
        for calm in [trim(title, ClipEdge::End, 1.75), along] {
            let merged = met(&scene.document, at_main([calm, timed.clone()]));
            assert!(merged.is_ok(), "{timed:?}: {:?}", merged.err());
        }
    }
    // Без ключей начало обрезают независимо от остального.
    let fade = turn(title, StyleParameter::Opacity, 40.0);
    let merged = met(&scene.document, at_main([start, fade])).unwrap();
    let clip = merged.clip(title).unwrap();
    assert_eq!((clip.start(), clip.style().opacity), (seconds(0.75), 40.0));

    let video = scene.next_video;
    let faster = EditorCommand::SetClipSpeeds {
        paces: vec![ClipPace {
            clip: video,
            speed: Speed::from_multiplier(2.0).unwrap().into(),
        }],
        gap: GapPolicy::Keep,
        links: LinkPolicy::IgnoreLinks,
    };
    disputed(
        &scene.document,
        "другая скорость и ключ",
        at_main([faster, opacity(video)]),
    );
}
