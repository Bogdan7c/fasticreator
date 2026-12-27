//! Правка пути клипа и точки, вокруг которой он вертится.
use super::{Clip, ClipOpError, ClipSights, EditOutcome, Project};
use crate::model::{
    ids::ClipId,
    keyframe::{Bend, KeyframeError, KeyframeParameter, OtherWhisker, StyleParameter, Whisker},
    knowledge::Knowledge,
    mask::MaskVector,
    time::Time,
};

/// Что сделать с путём. Время — от начала клипа.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathEdit {
    /// Поставить ключ на саму линию, не меняя её.
    Mark { at: Time },
    /// Согнуть путь в ключе иначе.
    Bend { at: Time, bend: Bend },
    /// Вести ус ключа: `tip` — его конец, считая от ключа.
    Pull {
        at: Time,
        side: Whisker,
        tip: MaskVector,
        other: OtherWhisker,
    },
    /// Сдвинуть весь путь.
    Shift { by: MaskVector },
    /// Сделать скорость одинаковой по всему пути. Форма не меняется.
    EvenOut,
}

/// Место клипа: одна ручка или две.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceAxes {
    Together,
    Apart,
}

impl Clip {
    /// Ведут ли место клипа чем-то одним: путём, или отдельными осями, или постоянным значением. Файл помнит только одно.
    pub(super) fn has_one_way_to_move(&self) -> bool {
        let is_on_path = self.keyframes.path().is_animated();
        let mut axes = StyleParameter::PLACE.into_iter();
        let has_axis_keys = axes.any(|axis| self.keyframes.track(axis).is_some());
        if is_on_path {
            !self.style.separate_axes && !has_axis_keys
        } else {
            self.style.separate_axes || !has_axis_keys
        }
    }

    /// Ведёт место тем же, чем `own`. Нужно виду графики, основе которого тем временем развели оси: по частям путь и оси не
    /// сходятся.
    pub(super) fn move_like(&mut self, own: &Self) {
        self.style.separate_axes = own.style.separate_axes;
        self.keyframes.take_place(&own.keyframes);
        self.keyframes.take(&StyleParameter::PLACE, &own.keyframes);
    }

    pub(super) fn set_path_point(
        &mut self,
        at: Time,
        place: MaskVector,
        bend: Bend,
    ) -> Result<(), KeyframeError> {
        if at > self.duration() {
            return Err(KeyframeError::OutsideClip);
        }
        if self.style.separate_axes {
            return Err(KeyframeError::ParameterNotAnimated);
        }
        self.keyframes.path_mut().upsert(at, place, bend)
    }

    fn edit_path(&mut self, edit: PathEdit) -> Result<(), KeyframeError> {
        let duration = self.duration();
        let path = self.keyframes.path_mut();
        if !path.is_animated() {
            return Err(KeyframeError::ParameterNotAnimated);
        }
        match edit {
            PathEdit::Mark { at } if at > duration => Err(KeyframeError::OutsideClip),
            PathEdit::Mark { at } => path.mark(at, Bend::default()),
            PathEdit::Bend { at, bend } => path.bend_at(at, bend),
            PathEdit::Pull {
                at,
                side,
                tip,
                other,
            } => path.pull(at, side, tip, other),
            PathEdit::Shift { by } => {
                path.shift(by);
                Ok(())
            }
            PathEdit::EvenOut => {
                path.even_out();
                Ok(())
            }
        }
    }

    /// Сдвигает место клипа во всё его время, есть у него ключи или нет.
    pub(super) fn shift_place(&mut self, by: MaskVector) {
        self.keyframes.path_mut().shift(by);
        for (parameter, by) in StyleParameter::PLACE.into_iter().zip([by.x, by.y]) {
            let moved = parameter.read(&self.style) + by;
            parameter.write(&mut self.style, moved);
            if let Some(track) = self.keyframes.track(parameter) {
                let moved = track.with_values(|key| key.value + by);
                self.keyframes.numbers_mut().replace(parameter, moved);
            }
        }
    }

    /// Переносит точку вращения. То, что видно в момент `seen_at`, остаётся на месте.
    fn move_pivot(&mut self, pivot: MaskVector, seen_at: Time, sights: &ClipSights) {
        let own = self.evaluated_style_at(seen_at);
        let shown = self.shown_style_at(seen_at, sights);
        let mut wanted = shown.clone();
        wanted.pivot = pivot;
        wanted.put_middle(shown.middle());
        // Клип мог ехать за предметом: на экране он сдвинут, а хранит свои ручки.
        let knobs = self.knobs_for_shown(&wanted, seen_at, sights);
        self.style.pivot = pivot;
        self.shift_place(MaskVector::new(
            knobs.pos_x - own.pos_x,
            knobs.pos_y - own.pos_y,
        ));
    }
}

impl Project {
    /// Ставит точку пути в шкале клипа. Новая проходится изгибом `bend`.
    pub(crate) fn set_clip_path_point(
        &mut self,
        clip: ClipId,
        at: Time,
        place: MaskVector,
        bend: Bend,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| clip.set_path_point(at, place, bend))
    }

    pub(crate) fn edit_clip_path(
        &mut self,
        clip: ClipId,
        edit: PathEdit,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| clip.edit_path(edit))
    }

    /// Собирает место клипа в одну ручку или разводит на две. Движение остаётся прежним.
    pub(crate) fn set_clip_place_axes(
        &mut self,
        clip: ClipId,
        axes: PlaceAxes,
    ) -> Result<EditOutcome, ClipOpError> {
        let frame = self.settings().frame_rate().frame_duration();
        self.edit_animation(clip, |clip| {
            // Одна ручка и две — разные адреса: связь остаётся движением.
            let [x, y] = StyleParameter::PLACE.map(KeyframeParameter::Style);
            for led in [KeyframeParameter::Position, x, y] {
                clip.bake_lead(led, frame);
            }
            let is_apart = axes == PlaceAxes::Apart;
            if is_apart {
                clip.keyframes.separate_axes();
            } else {
                let style = clip.style.clone();
                clip.keyframes.join_axes(&style);
            }
            clip.style.separate_axes = is_apart;
            Ok(())
        })
    }

    /// Содержимое клипа переехало внутри него на `by`, а на экране обязано остаться, где было: вместе с
    /// ним едет точка вращения, а клип — навстречу.
    pub(crate) fn hold_in_place(
        &mut self,
        clip: ClipId,
        by: MaskVector,
    ) -> Result<EditOutcome, ClipOpError> {
        self.edit_animation(clip, |clip| {
            if !(by.x.is_finite() && by.y.is_finite()) {
                return Err(KeyframeError::NotFiniteValue);
            }
            clip.style.pivot = clip.style.pivot.plus(by);
            clip.shift_place(by.times(-1.0));
            Ok(())
        })
    }

    /// Переносит точку, вокруг которой клип растёт и вертится: `pivot` — от середины клипа, пока
    /// он не увеличен и не повёрнут. Картинка в момент `seen_at` не двигается.
    pub(crate) fn set_clip_pivot(
        &mut self,
        clip: ClipId,
        pivot: MaskVector,
        seen_at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let sights = self.sights_of(clip, knowledge);
        self.edit_animation(clip, |clip| {
            if !(pivot.x.is_finite() && pivot.y.is_finite()) {
                return Err(KeyframeError::NotFiniteValue);
            }
            clip.move_pivot(pivot, seen_at, &sights);
            Ok(())
        })
    }
}

#[cfg(test)]
#[path = "path_edit_tests.rs"]
mod tests;
