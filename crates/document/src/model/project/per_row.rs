//! Графика по строкам таблицы: копия на каждую строку и проверка, помещаются ли слова.
use super::{Clip, ClipOpError, LinkPolicy, OutsideEdit, Project, SequenceId};
use crate::model::{
    clip_style::ClipStyle,
    ids::ClipId,
    knowledge::Knowledge,
    mask::MaskVector,
    outside::{OutsideValue, OutsideWhat},
    per_row::FilledRow,
    ruler,
    text::TextEdit,
    time::Time,
};
use property::Id;

impl Project {
    /// Ставит на графику значения первой строки, а за ней кладёт по копии на каждую следующую. Отдаёт все эти
    /// клипы по порядку строк.
    pub(crate) fn place_rows(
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
    pub fn with_row(&self, row: &FilledRow, knowledge: &Knowledge) -> Result<Self, ClipOpError> {
        let mut filled = self.clone();
        filled.edit_outside(row.clip, OutsideEdit::Put(row.values.clone()))?;
        filled.tie_together(knowledge);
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

    /// Ручки, чьи новые слова вылезут за край кадра. Те, что стояли за краем и раньше, не в счёт: так задумано.
    pub fn words_beyond_frame(
        &self,
        copy: &Clip,
        values: &[(Id, OutsideValue)],
        knowledge: &Knowledge,
    ) -> Vec<Id> {
        let Some(compound) = copy.compound() else {
            return Vec::new();
        };
        let Some(entry) = self.compound(compound) else {
            return Vec::new();
        };
        let words = values.iter().filter_map(|(id, value)| match value {
            OutsideValue::Words(words) => Some((*id, words)),
            _ => None,
        });
        let titles: Vec<(Id, ClipId, &String)> = words
            .flat_map(|(id, words)| {
                let knob = entry.outside().iter().find(move |knob| knob.id == id);
                let sockets = knob.into_iter().flat_map(|knob| &knob.sockets);
                let sockets = sockets.filter(|socket| socket.what == OutsideWhat::Words);
                sockets.map(move |socket| (id, socket.clip, words))
            })
            .collect();
        // Мерить нечего — и копию проекта заводить незачем.
        if titles.is_empty() {
            return Vec::new();
        }
        let Ok(mut inside) = self.opened_at(SequenceId::Compound(compound)) else {
            return Vec::new();
        };
        let frame = FrameEdge::of(self, copy);
        let was: Vec<bool> = titles
            .iter()
            .map(|(_, title, _)| frame.is_crossed_by(&inside, *title, knowledge))
            .collect();
        for (_, title, words) in &titles {
            // Запертый титр не изменится и в самой копии.
            let write = TextEdit::Write((*words).clone());
            if let Err(error) = inside.edit_clip_text(*title, write, knowledge) {
                eprintln!("Row check: {error:?}");
            }
        }
        let now = titles.iter().zip(was);
        let mut beyond: Vec<Id> = now
            .filter(|((_, title, _), was)| !was && frame.is_crossed_by(&inside, *title, knowledge))
            .map(|((id, _, _), _)| *id)
            .collect();
        beyond.dedup();
        beyond
    }
}

/// Край, за которым букв не видно, глазами содержимого копии.
struct FrameEdge {
    half: MaskVector,
    /// Место и масштаб самой копии и во сколько раз вписано содержимое. Содержимое с видео обрезает
    /// собственный кадр, и они ни при чём.
    placed: Option<(ClipStyle, f32)>,
}

impl FrameEdge {
    /// Буквы стоят на краю не до последней точки: половинку точки глаз не заметит.
    const SLACK: f32 = 1.0;

    fn of(project: &Project, copy: &Clip) -> Self {
        let drawn = copy.compound().filter(|inside| project.is_graphic(*inside));
        let frame = match copy.compound() {
            Some(inside) if drawn.is_none() => project.frame_inside(inside),
            _ => project.settings().material_frame(),
        };
        Self {
            half: MaskVector::new(frame.width() as f32, frame.height() as f32).times(0.5),
            placed: drawn.map(|inside| (copy.style().clone(), project.growth_of(inside))),
        }
    }

    /// Титр меряют посреди его срока: появление к этому времени кончилось.
    fn is_crossed_by(&self, inside: &Project, title: ClipId, knowledge: &Knowledge) -> bool {
        let Some(clip) = inside.clip(title) else {
            return false;
        };
        let middle = clip.start().ticks() + clip.duration().ticks() / 2;
        let area = ruler::area_on_frame(inside, &[title], Time::from_ticks(middle), knowledge);
        area.is_some_and(|area| {
            area.corners().into_iter().any(|corner| {
                let corner = self.on_frame(corner);
                corner.x.abs() > self.half.x + Self::SLACK
                    || corner.y.abs() > self.half.y + Self::SLACK
            })
        })
    }

    fn on_frame(&self, point: MaskVector) -> MaskVector {
        let placed = self.placed.as_ref();
        placed.map_or(point, |(style, growth)| {
            style.on_frame(point.times(*growth))
        })
    }
}

#[cfg(test)]
#[path = "per_row_tests.rs"]
mod tests;
