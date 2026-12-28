//! Цвета графики снаружи: какие цвета внутри есть и чем их заменил клип.
use super::{Clip, ClipContent, ClipOpError, EditOutcome, Project, SequenceId};
use crate::model::{
    ids::{ClipId, CompoundId},
    keyframe::KeyframeError,
    repaint::{Repaint, Shade},
};
use effect_catalog::KnobValues;
use property::Id;

/// Один цвет графики.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Swatch {
    pub shade: Shade,
    /// Скольким деталям он достался.
    pub parts: usize,
    /// Сколько места эти детали занимают вместе, в квадратных пикселях проекта.
    area: u64,
}

impl Clip {
    /// Перекраска клипа. `None` — красить у него нечего: он не составной.
    pub fn repaint(&self) -> Option<&Repaint> {
        matches!(self.content, ClipContent::Compound(_)).then_some(&self.repaint)
    }

    pub(super) fn repaint_mut(&mut self) -> Option<&mut Repaint> {
        matches!(self.content, ClipContent::Compound(_)).then_some(&mut self.repaint)
    }

    pub(super) fn keyed_repaint(&mut self) -> Result<&mut Repaint, KeyframeError> {
        self.repaint_mut()
            .ok_or(KeyframeError::ParameterNotAnimated)
    }

    /// Постоянные цвета, которыми клип покрашен сам.
    pub(super) fn shades(&self) -> Vec<Shade> {
        match &self.content {
            ClipContent::Shape(shape) => shape.shades(),
            ClipContent::Text { .. } => self
                .text_presentation()
                .map_or_else(Vec::new, |text| text.shades()),
            ClipContent::Media(_)
            | ClipContent::Compound(_)
            | ClipContent::Simulation(_)
            | ClipContent::Matter
            | ClipContent::Adjustment
            | ClipContent::Group { .. }
            | ClipContent::Instrument(_)
            | ClipContent::Force => Vec::new(),
        }
    }
}

impl Project {
    /// Цвета содержимого: сначала те, которыми покрашено больше деталей, а у равных — больше места.
    /// `look` — вид, который показывает копия.
    pub fn palette(&self, compound: CompoundId, look: Option<Id>) -> Vec<Swatch> {
        let mut palette: Vec<Swatch> = Vec::new();
        self.gather_shades(compound, look, &mut palette);
        palette.sort_by_key(|swatch| std::cmp::Reverse((swatch.parts, swatch.area)));
        palette
    }

    fn gather_shades(&self, compound: CompoundId, look: Option<Id>, palette: &mut Vec<Swatch>) {
        let Some(montage) = self.montage(SequenceId::Compound(compound)) else {
            return;
        };
        let entry = self.compound(compound);
        let look = look.and_then(|look| entry?.own_look(look));
        let from_below = montage.tracks().iter().rev();
        for clip in from_below.flat_map(|track| track.clips()) {
            let clip = look.and_then(|look| look.clip(clip.id())).unwrap_or(clip);
            // Составной клип сам себя не содержит, поэтому спуск кончается.
            if let Some(inner) = clip.compound() {
                self.gather_shades(inner, clip.look(), palette);
            }
            let size = clip.shape().map(|shape| shape.own_area().size);
            let area = size.map_or(0, |size| (size.x * size.y).abs() as u64);
            for shade in clip.shades() {
                match palette.iter_mut().find(|known| known.shade == shade) {
                    Some(known) => {
                        known.parts += 1;
                        known.area += area;
                    }
                    None => palette.push(Swatch {
                        shade,
                        parts: 1,
                        area,
                    }),
                }
            }
        }
    }

    /// Новые постоянные цвета графики. Прежний цвет снимает перекраску.
    pub(crate) fn repaint_clip(
        &mut self,
        clip: ClipId,
        colors: &KnobValues,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        if known.repaint().is_none() {
            return Err(ClipOpError::CompoundNotFound);
        }
        self.edit_animation(clip, |clip| {
            let repaint = clip.keyed_repaint()?;
            for (key, color) in colors {
                repaint.set_constant(*key, color);
            }
            Ok(())
        })
    }

    /// Снимает всю перекраску вместе с ключами.
    pub(crate) fn reset_paint(&mut self, clip: ClipId) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            *clip.keyed_repaint()? = Repaint::default();
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "paints_tests.rs"]
mod tests;
