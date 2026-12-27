//! Команды о том, кто кому принадлежит: родитель, группа, плашка по размеру текста.

use super::{CommandError, DocumentChange};
use crate::model::{
    beside::Beside,
    ids::ClipId,
    knowledge::Knowledge,
    mask::MaskVector,
    matte::Matte,
    project::{EditOutcome, FittedFrames, LineUp, Project},
    time::Time,
};

/// Правка семьи клипов. `at` — момент, в который смотрят на кадр: в нём ничего не сдвинется.
#[derive(Debug, Clone, PartialEq)]
pub enum FamilyEdit {
    /// `parent: None` — отпустить клип.
    SetParent {
        clip: ClipId,
        parent: Option<ClipId>,
        at: Time,
    },
    /// Собрать клипы в группу. `middle` — середина того, что у них видно.
    Group {
        clips: Vec<ClipId>,
        middle: MaskVector,
        at: Time,
    },
    Ungroup {
        group: ClipId,
        at: Time,
    },
    /// Спрятать или показать на таймлайне дорожки того, что внутри группы.
    Fold {
        group: ClipId,
        folded: bool,
    },
    /// Поставить клип за соседом; `None` — отпустить там, где он стоит.
    StandBeside {
        clip: ClipId,
        beside: Option<Beside>,
        at: Time,
    },
    /// Выстроить клипы в ряд или столбик.
    LineUp {
        clips: Vec<ClipId>,
        way: LineUp,
        at: Time,
    },
    /// Чьей картинкой вырезать клип; `None` — показать его целиком.
    SetMatte {
        clip: ClipId,
        matte: Option<Matte>,
    },
    /// Какие титры облегает плашка; пусто — размер снова задаёт рука.
    Wrap {
        plate: ClipId,
        titles: Vec<ClipId>,
        frames: FittedFrames,
        at: Time,
    },
}

pub(super) fn run(
    document: &mut Project,
    edit: FamilyEdit,
    knowledge: &Knowledge,
) -> Result<DocumentChange, CommandError> {
    // Правки многошаговые: отказ на полпути не должен оставить следа.
    let mut attempt = document.clone();
    let change = run_steps(&mut attempt, edit, knowledge).map_err(CommandError::Clip)?;
    *document = attempt;
    Ok(change)
}

fn run_steps(
    document: &mut Project,
    edit: FamilyEdit,
    knowledge: &Knowledge,
) -> Result<DocumentChange, crate::model::project::ClipOpError> {
    let or_unchanged = |outcome| match outcome {
        EditOutcome::Changed => DocumentChange::FamilyChanged,
        EditOutcome::Unchanged => DocumentChange::Unchanged,
    };
    match edit {
        FamilyEdit::SetParent { clip, parent, at } => document
            .set_clip_parent(clip, parent, at, knowledge)
            .map(or_unchanged),
        FamilyEdit::SetMatte { clip, matte } => {
            document.set_clip_matte(clip, matte).map(or_unchanged)
        }
        FamilyEdit::StandBeside { clip, beside, at } => document
            .set_clip_beside(clip, beside, at, knowledge)
            .map(or_unchanged),
        FamilyEdit::LineUp { clips, way, at } => document
            .line_up(&clips, way, at, knowledge)
            .map(or_unchanged),
        FamilyEdit::Group { clips, middle, at } => document
            .group_clips(&clips, middle, at, knowledge)
            .map(|group| DocumentChange::ClipsGrouped { group }),
        FamilyEdit::Ungroup { group, at } => document
            .ungroup_clip(group, at, knowledge)
            .map(|clips| DocumentChange::GroupReleased { clips }),
        FamilyEdit::Fold { group, folded } => document.fold_group(group, folded).map(or_unchanged),
        FamilyEdit::Wrap {
            plate,
            titles,
            frames,
            at,
        } => document
            .wrap_titles(plate, &titles, frames, at, knowledge)
            .map(or_unchanged),
    }
}
