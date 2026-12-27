//! Кадр, в котором живёт содержимое графики.
//!
//! Обычно он тот же, что у проекта. Графика из шаблона приносит свой: внутри ничего не пересчитывают и не
//! обрезают, а сама она вписана в кадр монтажа целиком, как снятое видео.
use super::{Compound, Project, SequenceId};
use crate::model::{
    frame_place::Refit,
    ids::CompoundId,
    mask::MaskVector,
    project::Clip,
    settings::{FrameSize, ProjectSettings},
};
use std::borrow::Cow;

impl Compound {
    pub(in crate::model::project) const fn with_frame(mut self, frame: Option<FrameSize>) -> Self {
        self.frame = frame;
        self
    }

    /// Свой кадр. `None` — тот же, что у проекта.
    pub const fn frame(&self) -> Option<FrameSize> {
        self.frame
    }
}

impl Project {
    /// Настройки открытого монтажа: у графики из шаблона кадр свой.
    ///
    /// Менять настройки проекта от них нельзя: чужой кадр ушёл бы в проект. Для этого есть
    /// [`Self::project_settings`].
    pub fn settings(&self) -> ProjectSettings {
        let open = match self.open_sequence() {
            SequenceId::Root => None,
            SequenceId::Compound(open) => self.compound(open).and_then(Compound::frame),
        };
        open.map_or(self.settings, |frame| {
            self.settings
                .with_frame_size(frame)
                .with_material_frame(frame)
        })
    }

    /// Настройки самого проекта, какой бы монтаж ни был открыт.
    pub const fn project_settings(&self) -> ProjectSettings {
        self.settings
    }

    /// Кадр содержимого составного клипа.
    pub fn frame_inside(&self, compound: CompoundId) -> FrameSize {
        let own = self.compound(compound).and_then(Compound::frame);
        own.unwrap_or_else(|| self.settings.material_frame())
    }

    /// Содержимое остаётся жить в кадре `frame`, каким бы ни стал кадр проекта.
    pub(crate) fn set_frame_inside(&mut self, compound: CompoundId, frame: FrameSize) {
        if let Some(entry) = self.compounds.find_mut(compound) {
            entry.frame = Some(frame);
        }
    }

    /// Во сколько раз содержимое увеличено, когда вписано в кадр открытого монтажа.
    pub fn growth_of(&self, compound: CompoundId) -> f32 {
        let sides = |frame: FrameSize| (frame.width() as f32, frame.height() as f32);
        let (own, outer) = (
            sides(self.frame_inside(compound)),
            sides(self.settings().material_frame()),
        );
        (outer.0 / own.0).min(outer.1 / own.1)
    }

    /// Проект, в котором содержимое `compound` можно мерить. Если кадр у него тот же, это сам проект.
    pub fn measured_for(&self, compound: CompoundId) -> Cow<'_, Self> {
        if self.frame_inside(compound) == self.settings().material_frame() {
            return Cow::Borrowed(self);
        }
        self.opened_at(SequenceId::Compound(compound))
            .map_or(Cow::Borrowed(self), Cow::Owned)
    }

    /// Ставит детали графики `compound` туда, где их было видно снаружи: их вынимают в открытый монтаж.
    /// Графика при этом стоит посередине и не увеличена.
    pub(super) fn grow_parts_of<'a>(
        &self,
        compound: CompoundId,
        parts: impl Iterator<Item = &'a mut Clip>,
    ) {
        let inside = self.measured_for(compound);
        if matches!(inside, Cow::Borrowed(_)) {
            return;
        }
        let refit = Refit {
            growth: self.growth_of(compound),
            shift: MaskVector::ZERO,
        };
        let widths = [&*inside, self].map(|project| project.settings().frame_size().width() as f32);
        for part in parts {
            let laid = |project: &Self| match part.compound() {
                Some(inner) => Some(project.growth_of(inner)),
                None => Some(project.picture_size(part.media_source()?)?.x),
            };
            // Файл или вложенная графика снаружи впишутся в другой кадр сами: правят только разницу.
            let difference = laid(&inside).zip(laid(self));
            let place = refit.place(&part.placement());
            part.stand(&place);
            if let Some((before, after)) = difference {
                part.grow_on_the_spot(before / after);
            }
            // Ширина строки задана долей кадра.
            if let Some(text) = &mut part.text_presentation {
                let mut room = text.style().room;
                room.longest *= widths[0] / widths[1];
                text.set_room(room);
            }
        }
    }
}

#[cfg(test)]
#[path = "frame_tests.rs"]
mod tests;
