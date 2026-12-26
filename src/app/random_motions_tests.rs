//! Случайные движения клипов для случайного монтажа.
use super::{Dice, seconds};
use crate::{
    app::EditorApp,
    editor::EditorCommand,
    model::{
        creative::Joint,
        ear::{Ear, EarSource},
        ids::ClipId,
        keyframe::{KeyframeParameter, TimeShift},
        lead::{KnobAddress, Lead, LeadScale, LeadSource, LeadWay},
        motion::{
            Cycle, CycleKind, Edge, MotionKind, MotionParameter, MoveOrder, MovePreset, Subject,
            TextUnit, TravelPreset,
        },
        project::{Clip, HandCare, KnobTake, MotionEdit, Project},
        time::Time,
    },
    test_support::transition,
};
use property::KnobValue;

fn random_kind(dice: &mut Dice, subject: Subject) -> MotionKind {
    let edge = dice.pick(&Edge::BOTH);
    let mut kind = match dice.roll(4) {
        0 | 1 => {
            let mut movement = dice.pick(&MovePreset::ALL).movement(subject);
            movement.unit = dice.pick(&TextUnit::ALL);
            movement.order = dice.pick(&MoveOrder::OF_COPIES);
            MotionKind::Move { edge, movement }
        }
        2 => MotionKind::Join {
            edge,
            duration: seconds(1.0),
            effect: transition(dice.pick(&["wipe", "slide", "cross_dissolve"])),
        },
        _ if dice.roll(2) == 0 => {
            let cycle = Cycle::new(dice.pick(&CycleKind::ALL), subject);
            MotionKind::Cycle(if dice.roll(2) == 0 {
                cycle.heard_by(Ear::new(EarSource::Everything, (20.0, 150.0)))
            } else {
                cycle
            })
        }
        _ => MotionKind::Travel(dice.pick(&TravelPreset::ALL).travel(subject)),
    };
    let known = MotionParameter::ALL.into_iter();
    let known: Vec<_> = known.filter(|one| one.read(&kind).is_some()).collect();
    let knob = dice.pick(&known);
    let limits = knob.described().limits();
    knob.write(&mut kind, dice.between(limits.least, limits.most));
    kind
}

/// Правит движения клипа. Отказ — тоже исход: слою и звуку подходит не всё.
pub(super) fn edit_motion(app: &EditorApp, dice: &mut Dice, clip: ClipId) -> EditorCommand {
    let known = app.document().clip(clip);
    let subject = known.and_then(|clip| clip.motion_subject());
    let subject = subject.unwrap_or(Subject::Picture);
    let motions = known.map_or(&[][..], |clip| clip.motions().as_slice());
    let chosen = (!motions.is_empty()).then(|| &motions[dice.roll(motions.len())]);
    let edit = match (dice.roll(7), chosen) {
        (0, Some(motion)) => MotionEdit::Remove(motion.id()),
        (1, Some(motion)) => MotionEdit::Switch {
            motion: motion.id(),
            is_on: !motion.is_on(),
        },
        (2, Some(motion)) => MotionEdit::Change {
            motion: motion.id(),
            kind: random_kind(dice, subject),
        },
        (3 | 4, _) => MotionEdit::Stretch {
            edge: dice.pick(&Edge::BOTH),
            length: seconds(f64::from(dice.between(0.0, 6.0))),
        },
        _ => MotionEdit::Add(random_kind(dice, subject)),
    };
    EditorCommand::EditClipMotion { clip, edit }
}

/// Связывает случайные ручки, правит связь или снимает её. Отказ — тоже исход: круг и чужой вид
/// значения проект не принимает.
pub(super) fn edit_lead(app: &EditorApp, dice: &mut Dice, clip: ClipId) -> EditorCommand {
    let document = app.document();
    let knobs = document.clip(clip).map(|clip| clip.leading_knobs());
    let knobs = knobs.filter(|knobs| !knobs.is_empty());
    let parameter = knobs.map_or(KeyframeParameter::Position, |knobs| dice.pick(&knobs));
    let tracks = document.tracks().iter();
    let clips: Vec<_> = tracks.flat_map(|track| track.clips()).collect();
    let leading = clips[dice.roll(clips.len())];
    let sources = leading.leading_knobs();
    let reader = KnobAddress {
        clip,
        knob: parameter,
    };
    let lead = match dice.roll(8) {
        0 => return EditorCommand::BakeClipLead { clip, parameter },
        1 => None,
        2 => Some(Lead::new(
            LeadSource::Sound(Ear::new(EarSource::Everything, (20.0, 150.0))),
            dice.pick(&LeadWay::ALL),
            LeadScale::Numbers {
                from: [0.0, 1.0],
                to: [0.0, dice.between(-50.0, 50.0)],
            },
        )),
        6 | 7 => random_formula(document, dice, reader, leading),
        _ if sources.is_empty() => None,
        _ => {
            let source = KnobAddress {
                clip: leading.id(),
                knob: dice.pick(&sources),
            };
            let lead = document.usual_lead(source, reader);
            lead.map(|mut lead| {
                lead.way = dice.pick(&LeadWay::ALL);
                if let LeadSource::Knob { delay, .. } = &mut lead.source {
                    *delay = TimeShift::between(
                        seconds(1.0),
                        seconds(f64::from(dice.between(0.0, 3.0))),
                    );
                }
                lead
            })
        }
    };
    EditorCommand::LeadClipKnob {
        clip,
        parameter,
        lead: lead.map(Box::new),
    }
}

/// Формула от своего значения, времени и чужой ручки; спящая — будит себя сама.
fn random_formula(
    document: &Project,
    dice: &mut Dice,
    reader: KnobAddress,
    leading: &Clip,
) -> Option<Lead> {
    let known = document.clip(reader.clip)?.lead(reader.knob);
    if let Some(sleeping) = known.filter(|lead| lead.formula().is_some() && !lead.is_on) {
        let mut awake = sleeping.clone();
        awake.is_on = true;
        return Some(awake);
    }
    let sources = leading.leading_knobs();
    let source = (!sources.is_empty()).then(|| KnobAddress {
        clip: leading.id(),
        knob: dice.pick(&sources),
    });
    let link = source.and_then(|source| document.formula_link(source, &[]));
    let usual = document.usual_formula(reader)?;
    let part = match link.as_ref().map(|link| (link.kind, &link.name)) {
        Some((formula::Kind::Number, name)) => format!("{name} / 4 + {name}.at(time - 1)"),
        Some((formula::Kind::Vector(_), name)) => format!("{name}.x"),
        _ => "time * 5".to_owned(),
    };
    let text = match usual.gives() {
        formula::Kind::Flag => format!("{part} > 20 || value"),
        _ => format!("value * 0.5 + {part}"),
    };
    Some(Lead::by_formula(
        usual.rewritten(text, link.into_iter().collect()),
    ))
}

/// Дубль рукой: случайная ручка, случайный отрезок, дёрганое движение.
pub(super) fn record_hand(app: &EditorApp, dice: &mut Dice, clip: ClipId) -> EditorCommand {
    let known = app.document().clip(clip);
    let knobs = known.map_or_else(Vec::new, Clip::recordable_knobs);
    let takes = (!knobs.is_empty()).then(|| {
        let parameter = dice.pick(&knobs);
        let known = known.and_then(|clip| clip.parameter_at(parameter, clip.start()));
        let length = dice.between(0.0, 2.0);
        let from = dice.between(0.0, 3.0);
        let count = (length * 30.0) as usize;
        let shaken = |dice: &mut Dice| {
            let by = dice.between(0.8, 1.2);
            known.as_ref().map(|value| match (value, value.number()) {
                (_, Some(number)) => KnobValue::Number(number * by),
                (KnobValue::Vector2([x, y]), _) => KnobValue::Vector2([x + by * 90.0, y * by]),
                (other, _) => other.clone(),
            })
        };
        let samples = (0..=count).filter_map(|index| {
            let at = seconds(f64::from(from) + index as f64 / 30.0);
            Some((at, shaken(dice)?))
        });
        KnobTake {
            parameter,
            samples: samples.collect(),
        }
    });
    EditorCommand::RecordClipKnobs {
        clip,
        takes: takes.into_iter().collect(),
        care: HandCare {
            smoothing: seconds(f64::from(dice.between(0.0, 0.3))),
            looseness: dice.between(0.0, 0.02),
        },
    }
}

/// Связи, у которых нет ведущей, и ручки, ушедшие в бесконечность.
pub(super) fn broken_lead(document: &Project) -> Option<String> {
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    clips.into_iter().find_map(|clip| {
        clip.leads().find_map(|(parameter, lead)| {
            let lost = lead
                .groups()
                .flatten()
                .find(|piece| document.clip(piece.clip).is_none());
            // Спящая формула вправе ждать пропавшую ручку: она ничего не ведёт.
            let is_led = lead.is_on && lead.groups().all(|pieces| !pieces.is_empty());
            let is_asleep = lead.formula().is_some() && !lead.is_on;
            let is_right = lead.formula().is_none_or(|formula| formula.is_right());
            if lost.is_some() || !is_right || !(is_led || is_asleep) {
                return Some(format!("ручку {parameter:?} некому вести: {lead:?}"));
            }
            let middle = Time::from_ticks((clip.start().ticks() + clip.end().ticks()) / 2);
            let shown = clip.parameter_at(parameter, middle);
            let is_fine = shown.as_ref().is_some_and(KnobValue::is_finite);
            (!is_fine).then(|| format!("ручка {parameter:?} показывает {shown:?}"))
        })
    })
}

/// Движения, которым у этого клипа не место.
pub(super) fn broken_motion(document: &Project) -> Option<String> {
    let clips = document.tracks().iter().flat_map(|track| track.clips());
    clips.into_iter().find_map(|clip| {
        let motions = clip.motions();
        let edges = Edge::BOTH.map(|edge| clip.edge_motion(edge).ticks());
        // Округление двух долей до тиков может дать лишний тик.
        if edges[0] + edges[1] > clip.duration().ticks() + 2 {
            return Some(format!("появление и уход длиннее клипа: {edges:?}"));
        }
        let subject = clip.motion_subject();
        let stranger = motions
            .as_slice()
            .iter()
            .find(|motion| subject.is_none_or(|subject| !motion.kind().suits(subject)));
        if let Some(stranger) = stranger {
            return Some(format!("чужое движение: {stranger:?}"));
        }
        let joins = |edge| motions.join_at(edge, clip.duration()).is_some();
        let doubled = document
            .transitions()
            .iter()
            .any(|transition| match transition.joint() {
                Joint::Cut { outgoing, incoming } => {
                    (outgoing == clip.id() && joins(Edge::Out))
                        || (incoming == clip.id() && joins(Edge::In))
                }
                Joint::Entrance(_) | Joint::Exit(_) => true,
            });
        doubled.then(|| "на одном краю два перехода".to_owned())
    })
}
