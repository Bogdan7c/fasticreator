//! Случайные движения клипов для случайного монтажа.
use super::{Dice, seconds};
use crate::{
    app::EditorApp,
    editor::EditorCommand,
    model::{
        creative::Joint,
        ear::{Ear, EarSource},
        ids::ClipId,
        motion::{
            Cycle, CycleKind, Edge, MotionKind, MotionParameter, MoveOrder, MovePreset, Subject,
            TextUnit, TravelPreset,
        },
        project::{MotionEdit, Project},
    },
    test_support::transition,
};

fn random_kind(dice: &mut Dice, subject: Subject) -> MotionKind {
    let edge = dice.pick(&Edge::BOTH);
    let mut kind = match dice.roll(4) {
        0 | 1 => {
            let mut movement = dice.pick(&MovePreset::ALL).movement(subject);
            movement.unit = dice.pick(&TextUnit::ALL);
            movement.order = dice.pick(&MoveOrder::ALL);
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
