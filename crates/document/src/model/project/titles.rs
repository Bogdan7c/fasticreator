//! Правка титров: текст и его вид меняются одной командой.
use super::{Clip, ClipContent, ClipOpError, EditOutcome, MotionEdit, Project, parts};
use crate::model::knowledge::Knowledge;
use crate::model::{ids::ClipId, motion::MotionKind, text::TextEdit};

impl Project {
    /// Шрифты всех титров, в том числе внутри составных клипов, без повторов.
    pub fn font_families(&self) -> Vec<String> {
        // Другой вид графики бывает набран другим шрифтом.
        let clips = self.clips_everywhere().chain(self.look_clips());
        let titles = clips.filter_map(Clip::text_presentation);
        let mut names: Vec<String> = titles
            .flat_map(|title| {
                let common = &title.style().format.font.family;
                let own = title.parts().as_slice().iter();
                std::iter::once(common).chain(own.filter_map(|part| part.style.family.as_ref()))
            })
            .cloned()
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    /// Правит титр. Неудача и повтор того, что уже есть, документ не трогают.
    pub(crate) fn edit_clip_text(
        &mut self,
        clip: ClipId,
        edit: TextEdit,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let motions = motions_of(&edit);
        let changed = self.editable_clip_mut(clip)?.edit_text(edit)?;
        match motions {
            None => Ok(changed),
            Some(motions) => {
                let moved = self.edit_clip_motion(clip, MotionEdit::Replace(motions), knowledge)?;
                Ok(changed.or(moved))
            }
        }
    }
}

/// Движения, которые титр надевает вместе с готовым видом. Вид без движений оставляет прежние.
pub(super) fn motions_of(edit: &TextEdit) -> Option<Vec<MotionKind>> {
    match edit {
        TextEdit::Dress(template) => Some(template.motions.clone()).filter(|all| !all.is_empty()),
        _ => None,
    }
}

impl Clip {
    pub(super) fn edit_text(&mut self, edit: TextEdit) -> Result<EditOutcome, ClipOpError> {
        let clip: &mut parts::Clip = self;
        let (ClipContent::Text { text }, Some(presentation)) =
            (&mut clip.content, &mut clip.text_presentation)
        else {
            return Err(ClipOpError::TextContentExpected);
        };
        let (mut new_text, mut new_presentation) = (text.clone(), presentation.clone());
        new_presentation
            .edit(&mut new_text, edit)
            .map_err(ClipOpError::Text)?;
        if new_text == *text && new_presentation == *presentation {
            return Ok(EditOutcome::Unchanged);
        }
        *text = new_text;
        *presentation = new_presentation;
        Ok(EditOutcome::Changed)
    }
}

#[cfg(test)]
#[path = "titles_tests.rs"]
mod tests;
