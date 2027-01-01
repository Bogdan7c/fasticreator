//! Фигуры на таймлайне: правка, место в кадре и то, куда фигура растёт.
use super::{Clip, ClipContent, ClipOpError, ClipSights, EditOutcome, LaidArea, Project};
use crate::model::{
    belonging::Stance,
    ids::ClipId,
    keyframe::{KeyframeError, KeyframeParameter},
    mask::MaskVector,
    shape::{EndShifts, LineEnd, PenPath, Shape, ShapeBuild, ShapeEdit, ShapeKnob},
    time::Time,
};
use property::{Id, KnobValue};

/// Ближе этого, в точках проекта, места считаются одним: числа с плавающей точкой не сходятся точно.
const SAME_PLACE: f32 = 0.01;

/// Путь, растянутый с рамки `from` на рамку `to`.
fn stretched(path: &PenPath, from: LaidArea, to: LaidArea) -> PenPath {
    // У прямой вдоль оси второй стороны нет, и растягивать по ней нечего.
    let ratio = |from: f32, to: f32| if from > 0.0 { to / from } else { 1.0 };
    let grown = MaskVector::new(ratio(from.size.x, to.size.x), ratio(from.size.y, to.size.y));
    let place = |place: MaskVector| {
        let away = place.minus(from.center);
        to.center
            .plus(MaskVector::new(away.x * grown.x, away.y * grown.y))
    };
    path.placed(place, grown)
}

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
    /// Концы линии стоят там, куда их увели предметы.
    pub fn shape_area(&self, at: Time, sights: &ClipSights) -> Option<LaidArea> {
        self.shape_area_with(at, self.held_ends_at(at, sights).shifts)
    }

    /// Та же рамка, пока концов линии никто не уводил.
    pub(super) fn area_before_ends_are_led(&self, at: Time) -> Option<LaidArea> {
        self.shape_area_with(at, EndShifts::default())
    }

    /// Держит ли что-нибудь концы линии: предмет в кадре, верёвка или пружина.
    pub(super) fn has_led_ends(&self) -> bool {
        let is_tied = |shape: &Shape| LineEnd::BOTH.iter().any(|end| shape.tie(*end).is_some());
        self.shape().is_some_and(is_tied) || self.tether().is_some()
    }

    fn shape_area_with(&self, at: Time, shifts: EndShifts) -> Option<LaidArea> {
        let (shape, local) = (self.shape()?, self.local_time(at));
        Some(shape.area_at(local, self.style.pivot, &shifts))
    }

    /// Меняет фигуру так, что её точка вращения не прыгает.
    ///
    /// У фигуры с размером точка остаётся на экране там же и на том же месте фигуры: у столбика с
    /// точкой внизу новая высота прибавляется сверху. Линия же стоит на экране сама, а точка, которую
    /// никто не двигал, переезжает в её новую середину.
    pub(super) fn change_shape(&mut self, change: impl FnOnce(&mut Shape)) {
        let Some(shape) = self.shape_mut() else {
            return;
        };
        let (before, build) = (shape.own_area(), shape.kind().build());
        change(shape);
        let after = shape.own_area();
        if before == after {
            return;
        }
        let pivot = self.style.pivot;
        if build != ShapeBuild::Box {
            // У новой линии точка стоит в нуле, а в нём же и её середина.
            let is_in_middle = pivot.minus(before.center).length() < SAME_PLACE;
            if is_in_middle {
                self.center_line(after.center);
            }
            return;
        }
        let carried = |pivot: f32, before: f32, after: f32| {
            if before > 0.0 {
                pivot * after / before
            } else {
                pivot
            }
        };
        self.style.pivot = MaskVector::new(
            carried(pivot.x, before.size.x, after.size.x),
            carried(pivot.y, before.size.y, after.size.y),
        );
        self.shift_place(pivot.minus(self.style.pivot));
    }

    /// Возвращает точку вращения в середину линии. Сама линия на экране стоит, где стояла.
    fn center_line(&mut self, middle: MaskVector) {
        let shown = self.style.on_frame(middle);
        let mut ends = ShapeKnob::ENDS.into_iter();
        let is_keyed = ends.any(|knob| self.moves(KeyframeParameter::Shape(knob.id())));
        // Ключи описывают весь ход концов, и сдвинуть одну постоянную часть значило бы его сломать:
        // тогда к середине едет сама точка.
        self.style.pivot = if is_keyed { middle } else { MaskVector::ZERO };
        if !is_keyed && let Some(shape) = self.shape_mut() {
            shape.shift(middle.times(-1.0));
        }
        self.shift_place(shown.minus(self.style.on_frame(self.style.pivot)));
    }

    /// Ставит рамку фигуры на `area` — в точках клипа, какими они были до правки, — и делает так,
    /// чтобы на экране в момент `at` она стояла именно там. Сторону, у которой есть ключи или
    /// связь, постоянное значение не меняет: такая сторона растёт от точки вращения.
    fn frame_shape(&mut self, area: LaidArea, at: Time) {
        let Some(shape) = self.shape() else {
            return;
        };
        if shape.kind().build() == ShapeBuild::Path {
            // Тянут то, что видно сейчас, а растёт весь путь: и остальные его ключи.
            let (local, still) = (self.local_time(at), EndShifts::default());
            let from = shape.area_at(local, self.style.pivot, &still);
            self.change_shape(|shape| shape.change_paths(|path| stretched(path, from, area)));
            return;
        }
        if shape.kind().build() != ShapeBuild::Box {
            return;
        }
        let seen = self.evaluated_style_at(at);
        let local = self.local_time(at);
        let own = shape.own_area().size;
        let now = shape
            .area_at(local, self.style.pivot, &EndShifts::default())
            .center;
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
        let Some(placed) = self.shape_area_with(at, EndShifts::default()) else {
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
    pub(crate) fn edit_clip_shape(
        &mut self,
        clip: ClipId,
        edit: ShapeEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        let known = self.clip(clip).and_then(Clip::shape).map(Shape::kind);
        if let (Some(known), ShapeEdit::Become(kind)) = (known, &edit)
            && !known.is_relative_of(*kind)
        {
            return Err(ClipOpError::ShapeUnrelated);
        }
        self.change_clip_shape(clip, |clip| clip.change_shape(|shape| shape.edit(edit)))
    }

    /// Ставит рамку фигуры туда, куда её дотянули в момент `at`; `area` — в точках самого клипа.
    pub(crate) fn frame_clip_shape(
        &mut self,
        clip: ClipId,
        area: LaidArea,
        at: Time,
    ) -> Result<EditOutcome, ClipOpError> {
        self.change_clip_shape(clip, |clip| clip.frame_shape(area, at))
    }

    pub(super) fn change_clip_shape(
        &mut self,
        clip_id: ClipId,
        change: impl FnOnce(&mut Clip),
    ) -> Result<EditOutcome, ClipOpError> {
        let clip = self.editable_clip_mut(clip_id)?;
        if clip.shape().is_none() {
            return Err(ClipOpError::ShapeExpected);
        }
        let mut changed = clip.clone();
        change(&mut changed);
        if changed == *clip {
            return Ok(EditOutcome::Unchanged);
        }
        let at = clip.start();
        let stance = |clip: &Clip| Stance::of_style(&clip.evaluated_style_at(at));
        let (before, after) = (stance(clip), stance(&changed));
        *clip = changed;
        self.hold_children(clip_id, before, after);
        Ok(EditOutcome::Changed)
    }
}

#[cfg(test)]
#[path = "shapes_tests.rs"]
mod tests;
