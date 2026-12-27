//! Ручка на экране присылает значение целиком, а двигали в ней одно поле. Соседнее, которое тем временем поменял другой,
//! остаётся его.
use super::{
    super::pairs::{fold, turn},
    *,
};
use crate::{
    editor::{GestureStamp, StampError},
    model::{
        chart::{ChartInk, ChartKind, ChartSpec},
        creative::{EffectKind, Joint},
        ids::{CompoundId, EffectId, MaskId, MotionId, TransitionId},
        keyframe::StyleParameter,
        knowledge::Knowledge,
        mask::{MaskOwner, MaskSettings, MaskShape, MaskTemplate},
        media::{MediaSourceSpec, MediaStreams},
        motion::{Cycle, CycleKind, MotionKind, Subject},
        project::{
            ClipEnds, ClipFades, EndLengths, EndMarks, FrameEdit, MaskEdit, MotionEdit, SafeZone,
            TableEdit, TableOutcome,
        },
        repaint::Shade,
        speed_curve::{FrameFill, SoundPitch, SpeedRendering},
        steadiness::Steadiness,
        table::TableSpec,
    },
    test_support::transition,
};
use property::KnobValue;

/// Всё, у чего ручка шлёт значение целиком.
struct Desk {
    table: Table,
    film: ClipId,
    effect: EffectId,
    transition: TransitionId,
    motion: MotionId,
    mask: MaskId,
    chart: CompoundId,
    folded: CompoundId,
}

pub(super) fn pulse() -> MotionKind {
    MotionKind::Cycle(Cycle::new(CycleKind::Pulse, Subject::Letters))
}

fn lengths() -> EndLengths {
    EndLengths {
        entrance: seconds(0.4),
        exit: seconds(0.4),
    }
}

fn zone() -> SafeZone {
    SafeZone {
        name: "Shorts".to_owned(),
        left: 0.05,
        top: 0.05,
        right: 0.05,
        bottom: 0.2,
    }
}

fn desk() -> Desk {
    let scene = scene();
    let (title, video) = (scene.title, scene.video);
    let mut document = scene.document.clone();
    let nothing = Knowledge::default();
    let sheet = "City\tPeople\nKyiv\t100\nLviv\t50";
    let sheet = TableSpec {
        name: "cities".to_owned(),
        sheet: sheets::read_cells(sheet).unwrap().sheet,
        ..TableSpec::default()
    };
    let Ok(TableOutcome::Added(cities)) = document.edit_table(TableEdit::Add(sheet), &nothing)
    else {
        panic!("таблица не завелась");
    };
    let ink = ChartInk {
        axis: Shade([100, 100, 100]),
        series: vec![Shade([200, 100, 50])],
    };
    let spec = ChartSpec {
        table: Some(cities),
        names: "City".to_owned(),
        values: "People".to_owned(),
        ..ChartSpec::fitting(ChartKind::Bars, document.settings().frame_size(), ink)
    };
    let chart = document
        .add_chart("People", spec, seconds(4.0), &nothing)
        .unwrap();
    let size = FrameSize::new(1920, 1080).unwrap();
    let film = MediaSourceSpec::new(
        "talk.mp4",
        MediaStreams::only(MediaKind::Video),
        seconds(20.0),
    );
    let film = document
        .add_source(film.with_video_frame_size(size))
        .unwrap();
    let track = document.add_track(TrackKind::Video, "");
    let spec = ClipSpec::media("talk.mp4", film, range(0.0, 4.0), Time::ZERO, Speed::NORMAL);
    let film = document.add_clip(track, spec).unwrap();
    let mut editor = EditorController::new(document);
    for command in [
        EditorCommand::AddTransition {
            joint: Joint::Cut {
                outgoing: video,
                incoming: scene.next_video,
            },
            kind: transition("wipe"),
            duration: seconds(0.5),
        },
        EditorCommand::EditClipMotion {
            clip: title,
            edit: MotionEdit::Add(pulse()),
        },
        EditorCommand::EditClipMask {
            clip: title,
            edit: MaskEdit::Add {
                owner: MaskOwner::Clip,
                template: MaskTemplate::centered(MaskShape::Ellipse, (1920.0, 1080.0)),
            },
        },
        EditorCommand::SetClipSteadiness {
            clip: film,
            steadiness: Some(Steadiness::default()),
        },
        EditorCommand::SetClipEnds {
            clip: title,
            ends: ClipEnds::Kept(EndMarks::Placed(lengths())),
        },
        EditorCommand::Frames(FrameEdit::SetZone {
            format: None,
            zone: Some(zone()),
        }),
        fold(scene.other_title),
    ] {
        let done = editor.apply(Place::MAIN, command.clone());
        done.unwrap_or_else(|error| panic!("{command:?}: {error:?}"));
    }
    let compounds = editor.confirmed_document().compounds().iter();
    let mut compounds = compounds.map(|compound| compound.id());
    let folded = compounds.find(|id| *id != chart).unwrap();
    let ends = EditorCommand::Compound(CompoundEdit::SetEnds {
        compound: folded,
        ends: Some(lengths()),
    });
    editor.apply(Place::MAIN, ends).unwrap();
    let document = editor.confirmed_document().clone();
    let clip = document.clip(title).unwrap();
    Desk {
        film,
        effect: clip.effects().instances()[0].id(),
        transition: document.transitions()[0].id(),
        motion: clip.motions().as_slice()[0].id(),
        mask: clip.masks().masks()[0].id(),
        chart,
        folded,
        table: Table {
            scene,
            editor: EditorController::new(document),
        },
    }
}

/// Что шлёт Анна, что Боб и что должно выйти.
pub(super) type Three = [EditorCommand; 3];

pub(super) fn three<T>(
    start: T,
    turns: [fn(T) -> T; 2],
    command: impl Fn(T) -> EditorCommand,
) -> Three
where
    T: Clone,
{
    let [ann, bob] = turns;
    [
        ann(start.clone()),
        bob(start.clone()),
        bob(ann(start.clone())),
    ]
    .map(command)
}

/// Тот же эффект, но числовая ручка `which` по счёту стоит иначе.
pub(super) fn nudged(kind: &EffectKind, which: usize) -> EffectKind {
    let others = kind.knobs().iter().filter_map(|knob| {
        let KnobValue::Number(number) = kind.settings()?.value(knob.id())? else {
            return None;
        };
        let other = kind.with_value(knob.id(), &KnobValue::Number(number * 0.5 + 0.1))?;
        (other != *kind).then_some(other)
    });
    others.collect::<Vec<_>>().swap_remove(which)
}

pub(super) fn cycle(motion: MotionKind) -> Cycle {
    match motion {
        MotionKind::Cycle(cycle) => cycle,
        other => panic!("движение стало другим: {other:?}"),
    }
}

fn cases(desk: &Desk) -> Vec<(&'static str, Three)> {
    let document = desk.table.document();
    let Scene {
        title,
        video,
        audio,
        ..
    } = desk.table.scene;
    let clip = document.clip(title).unwrap();
    let chart = document.compound(desk.chart).unwrap().chart().unwrap();
    let longer: [fn(EndLengths) -> EndLengths; 2] = [
        |ends| EndLengths {
            entrance: seconds(0.6),
            ..ends
        },
        |ends| EndLengths {
            exit: seconds(0.7),
            ..ends
        },
    ];
    let knobs: [fn(EffectKind) -> EffectKind; 2] =
        [|kind| nudged(&kind, 0), |kind| nudged(&kind, 1)];
    vec![
        (
            "вид целиком",
            three(
                clip.style().clone(),
                [
                    |mut style| {
                        style.opacity = 40.0;
                        style
                    },
                    |mut style| {
                        style.pos_x = 25.0;
                        style
                    },
                ],
                |style| EditorCommand::SetClipStyle { clip: title, style },
            ),
        ),
        (
            "нарастание и затухание",
            three(
                document.clip(audio).unwrap().fades(),
                [
                    |fades| ClipFades::new(seconds(0.5), fades.fade_out()),
                    |fades| ClipFades::new(fades.fade_in(), seconds(0.75)),
                ],
                |fades| EditorCommand::SetClipFades { clip: audio, fades },
            ),
        ),
        (
            "голос",
            three(
                document.clip(audio).unwrap().voice_care(),
                [
                    |care| care.with_evenness(60.0),
                    |care| care.with_cleaning(80.0),
                ],
                |care| EditorCommand::SetClipVoiceCare { clip: audio, care },
            ),
        ),
        (
            "звук и кадры при другой скорости",
            three(
                SpeedRendering::default(),
                [
                    |rendering| SpeedRendering {
                        pitch: SoundPitch::FollowSpeed,
                        ..rendering
                    },
                    |rendering| SpeedRendering {
                        frames: FrameFill::Blend,
                        ..rendering
                    },
                ],
                |rendering| EditorCommand::SetClipSpeedRendering {
                    clip: video,
                    rendering,
                },
            ),
        ),
        (
            "стабилизация",
            three(
                Steadiness::default(),
                [
                    |steadiness| steadiness.with_strength(35.0),
                    |steadiness| steadiness.with_most_zoom(12.0),
                ],
                |steadiness| EditorCommand::SetClipSteadiness {
                    clip: desk.film,
                    steadiness: Some(steadiness),
                },
            ),
        ),
        (
            "ручки эффекта",
            three(
                clip.effects().instance(desk.effect).unwrap().kind().clone(),
                knobs,
                |kind| EditorCommand::SetClipEffectKind {
                    clip: title,
                    effect: desk.effect,
                    kind,
                },
            ),
        ),
        (
            "ручки перехода",
            three(document.transitions()[0].kind().clone(), knobs, |kind| {
                EditorCommand::SetTransitionKind {
                    transition: desk.transition,
                    kind,
                }
            }),
        ),
        (
            "движение",
            three(
                pulse(),
                [
                    |motion| {
                        MotionKind::Cycle(Cycle {
                            strength: 30.0,
                            ..cycle(motion)
                        })
                    },
                    |motion| {
                        MotionKind::Cycle(Cycle {
                            period: seconds(3.0),
                            ..cycle(motion)
                        })
                    },
                ],
                |kind| EditorCommand::EditClipMotion {
                    clip: title,
                    edit: MotionEdit::Change {
                        motion: desk.motion,
                        kind,
                    },
                },
            ),
        ),
        (
            "выключатели маски",
            three(
                clip.mask(desk.mask).unwrap().settings(),
                [
                    |settings| MaskSettings {
                        enabled: false,
                        ..settings
                    },
                    |settings| MaskSettings {
                        inverted: true,
                        ..settings
                    },
                ],
                |settings| EditorCommand::EditClipMask {
                    clip: title,
                    edit: MaskEdit::Settings {
                        mask: desk.mask,
                        settings,
                        seen_at: Time::ZERO,
                    },
                },
            ),
        ),
        (
            "края клипа",
            three(lengths(), longer, |ends| EditorCommand::SetClipEnds {
                clip: title,
                ends: ClipEnds::Kept(EndMarks::Placed(ends)),
            }),
        ),
        (
            "края графики",
            three(lengths(), longer, |ends| {
                EditorCommand::Compound(CompoundEdit::SetEnds {
                    compound: desk.folded,
                    ends: Some(ends),
                })
            }),
        ),
        (
            "диаграмма",
            three(
                chart.spec.clone(),
                [
                    |spec| ChartSpec { gap: 33.0, ..spec },
                    |spec| ChartSpec {
                        thickness: 44.0,
                        ..spec
                    },
                ],
                |spec| {
                    EditorCommand::Compound(CompoundEdit::EditChart {
                        compound: desk.chart,
                        spec: Box::new(spec),
                    })
                },
            ),
        ),
        (
            "края кадра",
            three(
                zone(),
                [
                    |zone| SafeZone { left: 0.1, ..zone },
                    |zone| SafeZone {
                        bottom: 0.3,
                        ..zone
                    },
                ],
                |zone| {
                    EditorCommand::Frames(FrameEdit::SetZone {
                        format: None,
                        zone: Some(zone),
                    })
                },
            ),
        ),
    ]
}

/// Подтверждает жест Анны и, если велено, сперва смотрит на новый кадр.
fn let_go(editor: &mut EditorController, stamp: GestureStamp) -> GestureOutcome {
    let done = editor.commit_previewed(&by(ANN), stamp);
    done.unwrap_or_else(|refused| match refused {
        StampError::Recounted(stamp) => editor.commit_previewed(&by(ANN), stamp).unwrap(),
        StampError::Closed => panic!("жест закрыт"),
    })
}

/// Анна тянет одно поле, Боб в это время ставит соседнее, и в документе оба.
pub(super) fn both_stay(told: &str, document: &Project, [ann, bob, both]: Three) {
    let mut wanted = EditorController::new(document.clone());
    wanted.apply_by(&by(BOB), Place::MAIN, both).unwrap();
    // Шаг жеста и кадр предпросмотра повторяются разными дорогами.
    for is_step in [false, true] {
        let mut editor = EditorController::new(document.clone());
        editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
        let ann = ann.clone();
        if is_step {
            let part = EditorCommand::Group(vec![ann]);
            editor.apply_by(&by(ANN), Place::MAIN, part).unwrap();
        } else {
            editor.preview_by(ANN, ann).unwrap();
        }
        let stamp = editor.gesture_stamp(ANN).unwrap();
        editor.apply_by(&by(BOB), Place::MAIN, bob.clone()).unwrap();
        let done = let_go(&mut editor, stamp);
        assert!(
            matches!(done, GestureOutcome::Committed(_)),
            "{told}: {done:?}"
        );
        assert!(
            editor.confirmed_document() == wanted.confirmed_document(),
            "{told}: чужое поле затёрто"
        );
    }
}

#[test]
fn a_neighbouring_field_stays_with_its_author() {
    let desk = desk();
    for (told, commands) in cases(&desk) {
        both_stay(told, desk.table.document(), commands);
    }
}

/// То же поле — уже спор. Картинка под рукой Анны не изменилась, но подтвердить её не глядя нельзя.
#[test]
fn the_same_field_asks_to_look_again() {
    let mut table = table();
    let title = table.scene.title;
    let opacity = |value| turn(title, StyleParameter::Opacity, value);
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    table.editor.preview_by(ANN, opacity(30.0)).unwrap();
    let stamp = table.editor.gesture_stamp(ANN).unwrap();
    table.edit(BOB, opacity(70.0));
    let shown = table.editor.document_for(ANN).clip(title).unwrap();
    assert_eq!(shown.style().opacity, 30.0);
    let refused = table.editor.commit_previewed(&by(ANN), stamp);
    assert!(
        matches!(refused, Err(StampError::Recounted(_))),
        "{refused:?}"
    );
    assert_eq!(table.opacity(), 70.0, "отказ ничего не меняет");
    // Посмотрела и решила по-своему.
    let done = let_go(&mut table.editor, stamp);
    assert!(matches!(done, GestureOutcome::Committed(_)));
    assert_eq!(table.opacity(), 30.0);
}

/// Анна держит удалённым титр, а Боб в это время его переписал.
#[test]
fn a_clip_held_deleted_is_not_lost_with_new_words() {
    let mut table = table();
    let title = table.scene.title;
    table.editor.begin_gesture_by(ANN, Place::MAIN).unwrap();
    table.editor.preview_by(ANN, delete(title)).unwrap();
    let stamp = table.editor.gesture_stamp(ANN).unwrap();
    let words = TextEdit::Write("Bob wrote a long text".to_owned());
    table.edit(BOB, super::super::pairs::text(title, words));
    let refused = table.editor.commit_previewed(&by(ANN), stamp);
    assert!(
        matches!(refused, Err(StampError::Recounted(_))),
        "{refused:?}"
    );
    assert!(table.document().clip(title).is_some());
}
