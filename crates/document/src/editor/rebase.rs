//! Правка руки поверх чужой: меняет только то, чего рука касалась.
//!
//! Ручка на экране часто присылает значение целиком: оба нарастания звука, все ручки перехода. Пока жест открыт, другой
//! меняет соседнее поле того же значения, и повтор жеста вернул бы его назад. Поэтому поле, которого рука не трогала,
//! берут у документа, на который жест ложится.
use super::{CommandError, CompoundEdit, EditorCommand, outcome::DocumentChange, publish};
use crate::model::{
    creative::EffectKind,
    ids::ClipId,
    inherit::{Inherit, Way},
    knowledge::Knowledge,
    motion::MotionKind,
    project::{
        CaptionEdit, Clip, ClipEnds, EndLengths, EndMarks, FrameEdit, MaskEdit, MotionEdit, Place,
        Project, TrackEffectChange, TrackingEdit,
    },
};

/// Рука, которая ведёт жест: где она правит и что в это время посчитано.
#[derive(Clone, Copy)]
pub(super) struct Hand<'a> {
    pub(super) place: Place,
    pub(super) knowledge: &'a Knowledge,
}

/// Какими документ видел автор команды. Не тронуто поле, которое стоит в команде так же, как в одном из них: о чужой правке
/// автор мог уже знать, а мог составить команду по тому, с чего жест начат.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) at_start: Project,
    pub(super) lately: Project,
}

impl Hand<'_> {
    pub(super) fn carry_out(
        self,
        document: &mut Project,
        command: EditorCommand,
    ) -> Result<DocumentChange, CommandError> {
        publish::carry_out_in_hand(document, self.place, command, self.knowledge)
    }

    /// Та же команда для основы `ground`. Пока основу никто не менял, это она сама.
    pub(super) fn laid_on(
        self,
        command: &EditorCommand,
        seen: &Seen,
        ground: &Project,
    ) -> EditorCommand {
        if ground.is_same(&seen.lately) && ground.is_same(&seen.at_start) {
            return command.clone();
        }
        let read = |document: &Project| document.seen_from(self.place, self.knowledge);
        let documents = [&seen.lately, &seen.at_start, ground].map(read);
        match &documents {
            [Ok(lately), Ok(at_start), Ok(now)] => {
                let shift = Shift {
                    seen: [lately, at_start],
                    now,
                };
                shift.command(command)
            }
            // Места больше нет: об этом скажет сама команда.
            _ => command.clone(),
        }
    }
}

/// Что стало с документом, пока команда шла: каким его видел автор и каким он стал.
#[derive(Clone, Copy)]
struct Shift<'a> {
    seen: [&'a Project; 2],
    now: &'a Project,
}

impl Shift<'_> {
    /// Значение из команды, в котором нетронутые поля взяты у нынешнего документа. `known` находит это значение в документе.
    fn own<T: Inherit + Clone>(self, value: &T, known: impl Fn(&Project) -> Option<T>) -> T {
        let Some(now) = known(self.now) else {
            return value.clone();
        };
        let seen = self.seen.into_iter().filter_map(&known);
        seen.fold(value.clone(), |value, seen| {
            value.inherited(&seen, &now, Way::Edits)
        })
    }

    fn own_in_clip<T: Inherit + Clone>(
        self,
        clip: ClipId,
        value: &T,
        known: impl Fn(&Clip) -> Option<T>,
    ) -> T {
        self.own(value, |document| known(document.clip(clip)?))
    }

    /// Эта же правка, но нетронутого автором она не называет. Команды, которые и так зовут одно свойство, остаются собой.
    fn command(self, command: &EditorCommand) -> EditorCommand {
        let mut own = command.clone();
        match &mut own {
            EditorCommand::SetClipStyle { clip, style } => {
                let [Some(lately), Some(at_start)] = self.seen.map(|it| it.clip(*clip)) else {
                    return own;
                };
                let since_start = style.edits_since(at_start.style());
                let mut edits = style.edits_since(lately.style());
                edits.retain(|edit| since_start.contains(edit));
                return EditorCommand::EditClipStyle { clip: *clip, edits };
            }
            EditorCommand::SetClipFades { clip, fades } => {
                *fades = self.own_in_clip(*clip, fades, |clip| Some(clip.fades()));
            }
            EditorCommand::SetClipVoiceCare { clip, care } => {
                *care = self.own_in_clip(*clip, care, |clip| Some(clip.voice_care()));
            }
            EditorCommand::SetClipSpeedRendering { clip, rendering } => {
                let known = |clip: &Clip| Some(clip.speed_rendering());
                *rendering = self.own_in_clip(*clip, rendering, known);
            }
            EditorCommand::SetClipSteadiness {
                clip,
                steadiness: Some(steadiness),
            } => {
                let known = |clip: &Clip| clip.steadiness().copied();
                *steadiness = self.own_in_clip(*clip, steadiness, known);
            }
            EditorCommand::SetClipEnds {
                clip,
                ends: ClipEnds::Kept(EndMarks::Placed(lengths)),
            } => {
                *lengths = self.own_in_clip(*clip, lengths, |clip| placed(clip.ends()));
            }
            EditorCommand::SetClipEffectKind { clip, effect, kind } => {
                let known = |clip: &Clip| -> Option<EffectKind> {
                    Some(clip.effects().instance(*effect)?.kind().clone())
                };
                *kind = self.own_in_clip(*clip, kind, known);
            }
            EditorCommand::LeadClipKnob {
                clip,
                parameter,
                lead: Some(lead),
            } => {
                let known = |clip: &Clip| clip.lead(*parameter).cloned();
                **lead = self.own_in_clip(*clip, lead, known);
            }
            EditorCommand::SetTransitionKind { transition, kind } => {
                *kind = self.own(kind, |document| {
                    let mut known = document.transitions().iter();
                    Some(known.find(|one| one.id() == *transition)?.kind().clone())
                });
            }
            EditorCommand::ChangeTrackEffects {
                track,
                change: TrackEffectChange::Adjust { effect, kind },
            } => {
                *kind = self.own(kind, |document| {
                    let effects = document.track(*track)?.effects();
                    Some(effects.instance(*effect)?.kind().clone())
                });
            }
            EditorCommand::EditClipMotion { clip, edit } => self.motion(*clip, edit),
            EditorCommand::EditCaptions { edits } => {
                for edit in edits {
                    if let CaptionEdit::Motion { sample, edit } = edit {
                        self.motion(*sample, edit);
                    }
                }
            }
            EditorCommand::EditClipMask { clip, edit } => self.mask(*clip, edit),
            EditorCommand::EditTracking(edit) => self.tracking(edit),
            EditorCommand::Compound(edit) => self.compound(edit),
            EditorCommand::Frames(FrameEdit::SetZone {
                format,
                zone: Some(zone),
            }) => {
                *zone = self.own(zone, |document| {
                    let formats = document.formats();
                    let known = match &*format {
                        Some(format) => formats.get(*format)?.zone(),
                        None => formats.main_zone(),
                    };
                    known.cloned()
                });
            }
            EditorCommand::Group(parts) => {
                for part in parts {
                    *part = self.command(part);
                }
            }
            _ => {}
        }
        own
    }

    fn motion(self, clip: ClipId, edit: &mut MotionEdit) {
        if let MotionEdit::Change { motion, kind } = edit {
            let known = |clip: &Clip| -> Option<MotionKind> {
                Some(clip.motions().get(*motion)?.kind().clone())
            };
            *kind = self.own_in_clip(clip, kind, known);
        }
    }

    fn mask(self, clip: ClipId, edit: &mut MaskEdit) {
        match edit {
            MaskEdit::Settings { mask, settings, .. } => {
                let known = |clip: &Clip| Some(clip.mask(*mask)?.settings());
                *settings = self.own_in_clip(clip, settings, known);
            }
            MaskEdit::Follow {
                mask,
                follow: Some(follow),
                ..
            } => {
                let known = |clip: &Clip| clip.mask(*mask)?.follow().copied();
                *follow = self.own_in_clip(clip, follow, known);
            }
            MaskEdit::Object { mask, object } => {
                let known = |clip: &Clip| clip.mask(*mask)?.object().cloned();
                *object = self.own_in_clip(clip, object, known);
            }
            _ => {}
        }
    }

    fn tracking(self, edit: &mut TrackingEdit) {
        match edit {
            TrackingEdit::Follow {
                clip,
                follow: Some(follow),
                ..
            } => {
                *follow = self.own_in_clip(*clip, follow, |clip| clip.follow().copied());
            }
            TrackingEdit::HoldEnd {
                clip,
                end,
                follow: Some(follow),
                ..
            } => {
                let known = |clip: &Clip| clip.shape()?.tie(*end).copied();
                *follow = self.own_in_clip(*clip, follow, known);
            }
            _ => {}
        }
    }

    fn compound(self, edit: &mut CompoundEdit) {
        match edit {
            CompoundEdit::SetEnds {
                compound,
                ends: Some(ends),
            } => *ends = self.own(ends, |document| document.compound(*compound)?.ends()),
            CompoundEdit::EditChart { compound, spec } => {
                **spec = self.own(spec, |document| {
                    Some(document.compound(*compound)?.chart()?.spec.clone())
                });
            }
            _ => {}
        }
    }
}

const fn placed(ends: ClipEnds) -> Option<EndLengths> {
    match ends {
        ClipEnds::Kept(EndMarks::Placed(lengths)) => Some(lengths),
        ClipEnds::Kept(EndMarks::Auto) | ClipEnds::ByKind | ClipEnds::Loose => None,
    }
}
