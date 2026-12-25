//! Графика по строкам таблицы: копия на каждую строку и проверка, помещаются ли слова.
use super::{Clip, ClipOpError, LinkPolicy, OutsideEdit, Project, SequenceId};
use crate::model::{
    ids::ClipId,
    outside::{OutsideValue, OutsideWhat},
    per_row::FilledRow,
    ruler,
    time::Time,
};
use property::Id;

impl Project {
    /// Ставит на графику значения первой строки, а за ней кладёт по копии на каждую следующую. Отдаёт все эти
    /// клипы по порядку строк.
    pub fn place_rows(
        &mut self,
        clip: ClipId,
        rows: Vec<Vec<(Id, OutsideValue)>>,
        links: LinkPolicy,
    ) -> Result<Vec<ClipId>, ClipOpError> {
        let halves = self.compound_halves(clip)?;
        // Какое место в наборе занимает картинка: в копиях оно то же.
        let picture = halves.iter().position(|half| *half == clip).unwrap_or(0);
        let fragment = self.copy_clip_fragment(&halves)?;
        let mut placed = Vec::new();
        for values in rows {
            let target = match placed.last().copied() {
                None => clip,
                Some(previous) => {
                    let end = self.clip(previous).map(Clip::end);
                    let end = end.ok_or(ClipOpError::ClipNotFound)?;
                    let copies = self.paste_clip_fragment(&fragment, end, links)?;
                    *copies.get(picture).ok_or(ClipOpError::ClipNotFound)?
                }
            };
            self.edit_outside(target, OutsideEdit::Put(values))?;
            placed.push(target);
        }
        Ok(placed)
    }

    /// Проект, в котором графика показывает эту строку.
    pub fn with_row(&self, row: &FilledRow) -> Result<Self, ClipOpError> {
        let mut filled = self.clone();
        filled.edit_outside(row.clip, OutsideEdit::Put(row.values.clone()))?;
        filled.tie_together();
        Ok(filled)
    }

    /// Во сколько раз ужмутся слова `words`, если поставить их ручке `knob` графики `copy`. Единица —
    /// помещаются как есть.
    pub fn squeeze_in(&self, copy: &Clip, knob: Id, words: &str) -> f32 {
        let Some(compound) = copy.compound() else {
            return 1.0;
        };
        let Some(entry) = self.compound(compound) else {
            return 1.0;
        };
        let look = copy
            .look_at(Time::ZERO)
            .and_then(|look| entry.own_look(look));
        let knob = entry.outside().iter().find(|known| known.id == knob);
        let sockets = knob.into_iter().flat_map(|knob| &knob.sockets);
        let sockets = sockets.filter(|socket| socket.what == OutsideWhat::Words);
        let frame = self.settings().material_frame();
        let squeezes = sockets.filter_map(|socket| {
            let own = look.and_then(|look| look.clip(socket.clip));
            let title = own.or_else(|| self.clip_in(SequenceId::Compound(compound), socket.clip));
            Some(ruler::squeeze_of(words, title?, frame))
        });
        squeezes.fold(1.0, f32::min)
    }
}

#[cfg(test)]
#[path = "per_row_tests.rs"]
mod tests;
