//! Фигуры на таймлайне: правка, место в кадре и то, куда фигура растёт.
use super::{Clip, ClipContent, ClipOpError, EditOutcome, LaidArea, Project};
use crate::model::{
    ids::ClipId,
    keyframe::{KeyframeError, KeyframeParameter},
    mask::MaskVector,
    shape::{Shape, ShapeEdit, ShapeKnob},
    time::Time,
};
use property::{Id, KnobValue};

impl Clip {
    /// Фигура клипа. `None` — клип показывает не фигуру.
    pub fn shape(&self) -> Option<&Shape> {
        match &self.content {
            ClipContent::Shape(shape) => Some(shape),
            _ => None,
        }
    }

    pub(super) fn shape_mut(&mut self) -> Option<&mut Shape> {
        match &mut self.content {
            ClipContent::Shape(shape) => Some(shape),
            _ => None,
        }
    }

    pub(super) fn keyed_shape(&mut self) -> Result<&mut Shape, KeyframeError> {
        self.shape_mut().ok_or(KeyframeError::ParameterNotAnimated)
    }

    /// Рамка фигуры от середины клипа, пока его не двигали. Без обводки: её край у рамки не меряют.
    pub fn shape_area(&self, at: Time) -> Option<LaidArea> {
        let (shape, local) = (self.shape()?, self.local_time(at));
        Some(LaidArea {
            center: shape.shift_at(local, self.style.pivot),
            size: shape.size_at(local),
        })
    }

    /// Меняет фигуру так, что её точка вращения остаётся на экране там же и стоит на том же месте
    /// фигуры: у столбика с точкой внизу новая высота прибавляется сверху.
    pub(super) fn change_shape(&mut self, change: impl FnOnce(&mut Shape)) {
        let Some(shape) = self.shape_mut() else {
            return;
        };
        let before = shape.own_size();
        change(shape);
        let after = shape.own_size();
        if before == after {
            return;
        }
        let carried = |pivot: f32, before: f32, after: f32| {
            if before > 0.0 {
                pivot * after / before
            } else {
                pivot
            }
        };
        let pivot = self.style.pivot;
        self.style.pivot = MaskVector::new(
            carried(pivot.x, before.x, after.x),
            carried(pivot.y, before.y, after.y),
        );
        self.shift_place(pivot.minus(self.style.pivot));
    }

    /// Ставит рамку фигуры на `area` — в точках клипа, какими они были до правки, — и делает так,
    /// чтобы на экране в момент `at` она стояла именно там. Сторону, у которой есть ключи или
    /// связь, постоянное значение не меняет: такая сторона растёт от точки вращения.
    fn frame_shape(&mut self, area: LaidArea, at: Time) {
        let Some(shape) = self.shape() else {
            return;
        };
        let seen = self.evaluated_style_at(at);
        let local = self.local_time(at);
        let (own, now) = (shape.own_size(), shape.shift_at(local, self.style.pivot));
        let is_free = ShapeKnob::SIZE.map(|knob| !self.moves(KeyframeParameter::Shape(knob.id())));
        let pick = |is_free, wanted: f32, kept: f32| if is_free { wanted } else { kept };
        let center = MaskVector::new(
            pick(is_free[0], area.center.x, now.x),
            pick(is_free[1], area.center.y, now.y),
        );
        let size = [
            pick(is_free[0], area.size.x, own.x),
            pick(is_free[1], area.size.y, own.y),
        ];
        let wanted = seen.on_frame(center);
        self.change_shape(|shape| {
            for (knob, side) in ShapeKnob::SIZE.into_iter().zip(size) {
                shape.set_constant(knob.id(), &side.into());
            }
        });
        let Some(placed) = self.shape_area(at) else {
            return;
        };
        let shown = self.evaluated_style_at(at).on_frame(placed.center);
        self.shift_place(wanted.minus(shown));
    }

    pub(super) fn set_shape_constant(&mut self, key: Id, value: &KnobValue) {
        self.change_shape(|shape| shape.set_constant(key, value));
    }
}

impl Project {
    /// Правит фигуру. Повтор того, что уже есть, документ не трогает.
    pub fn edit_clip_shape(
        &mut self,
        clip: ClipId,
        edit: ShapeEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        self.change_clip_shape(clip, |clip| clip.change_shape(|shape| shape.edit(edit)))
    }

    /// Ставит рамку фигуры туда, куда её дотянули в момент `at`; `area` — в точках самого клипа.
    pub fn frame_clip_shape(
        &mut self,
        clip: ClipId,
        area: LaidArea,
        at: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        self.change_clip_shape(clip, |clip| clip.frame_shape(area, at))
    }

    fn change_clip_shape(
        &mut self,
        clip: ClipId,
        change: impl FnOnce(&mut Clip),
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip)?;
        if clip.shape().is_none() {
            return Err(ClipOpError::ShapeExpected);
        }
        let mut changed = clip.clone();
        change(&mut changed);
        if changed == *clip {
            return Ok(EditOutcome::Unchanged);
        }
        *clip = changed;
        Ok(EditOutcome::Changed)
    }
}

#[cfg(test)]
#[path = "shapes_tests.rs"]
mod tests;
