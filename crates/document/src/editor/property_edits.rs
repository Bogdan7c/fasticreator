//! Правки отдельных свойств: соседние остаются такими, какие в документе сейчас, а не какими их видел тот, кто правит.
use super::{CommandError, DocumentChange, applying::edited};
use crate::model::{
    clip_style::StyleEdit,
    ids::{ClipId, EffectId},
    knowledge::Knowledge,
    project::Project,
    settings::SettingsEdit,
};
use color::LutInput;
use effect_catalog::KnobValues;

pub(super) fn clip_style(
    document: &mut Project,
    clip: ClipId,
    edits: &[StyleEdit],
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    document
        .edit_clip_style(clip, edits, knowledge)
        .map(|outcome| edited(outcome, DocumentChange::ClipStyleChanged { clip }))
        .map_err(CommandError::Clip)
}

pub(super) fn effect_knobs(
    document: &mut Project,
    clip: ClipId,
    effect: EffectId,
    values: &KnobValues,
) -> Result<DocumentChange, CommandError> {
    document
        .set_clip_effect_knobs(clip, effect, values)
        .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
        .map_err(CommandError::Clip)
}

pub(super) fn lut_input(
    document: &mut Project,
    clip: ClipId,
    effect: EffectId,
    input: LutInput,
) -> Result<DocumentChange, CommandError> {
    document
        .set_clip_lut_input(clip, effect, input)
        .map(|outcome| edited(outcome, DocumentChange::ClipEffectsChanged { clip }))
        .map_err(CommandError::Clip)
}

pub(super) fn settings(
    document: &mut Project,
    edits: &[SettingsEdit],
) -> Result<DocumentChange, CommandError> {
    document
        .edit_settings(edits)
        .map(|outcome| edited(outcome, DocumentChange::SettingsChanged))
        .map_err(CommandError::Model)
}
