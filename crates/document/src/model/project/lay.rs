//! Укладка на поверхность: поставить титр или картинку внутрь неё либо растянуть ровно по углам.
//!
//! Перспективу добавляет привязка, а здесь меняются обычные ручки клипа: место, размер и поворот.
//! Поэтому уложенное дальше правят как всегда.
use super::{Clip, ClipOpError, EditOutcome, Follower, Project};
use crate::model::{
    clip_style::ClipStyle, ids::ClipId, keyframe::StyleParameter, knowledge::Knowledge,
    mask::MaskVector, time::Time, tracking::Outline,
};

/// Какую часть поверхности занимает то, что положили внутрь: поля видны, но невелики.
const INSIDE: f32 = 0.9;

/// Как лечь на поверхность.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Laying {
    /// Целиком внутрь, с прежними пропорциями.
    Inside,
    /// Ровно по четырём углам: пропорции берутся у поверхности.
    Fill,
}

/// Что видно у клипа, когда его ручки не тронуты: прямоугольник в пикселях проекта от середины
/// клипа. У титра это буквы, а не весь кадр.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LaidArea {
    pub center: MaskVector,
    pub size: MaskVector,
}

essence::essence! {
    struct LaidArea { center, size }
}

impl LaidArea {
    /// Прямоугольник вокруг точек. `None` — точек нет или их места не числа.
    pub fn around(points: impl IntoIterator<Item = MaskVector>) -> Option<Self> {
        let mut points = points.into_iter().filter(|point| point.is_finite());
        let first = points.next()?;
        let (low, high) = points.fold((first, first), |(low, high), it| {
            (
                MaskVector::new(low.x.min(it.x), low.y.min(it.y)),
                MaskVector::new(high.x.max(it.x), high.y.max(it.y)),
            )
        });
        Some(Self {
            center: low.plus(high).times(0.5),
            size: high.minus(low),
        })
    }

    /// Та же рамка, раздвинутая на `by` с каждой стороны.
    pub fn grown(self, by: MaskVector) -> Self {
        Self {
            size: self.size.plus(by.times(2.0)),
            ..self
        }
    }

    /// Углы по часовой стрелке от левого верхнего.
    pub fn corners(self) -> [MaskVector; 4] {
        let half = self.size.times(0.5);
        [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| {
            let away = MaskVector::new(half.x * x, half.y * y);
            self.center.plus(away)
        })
    }
}

impl Project {
    /// Картинка клипа, пока его ручки не тронуты. `None` — у клипа нет картинки из файла. Клип
    /// может стоять и не в открытом монтаже.
    pub fn area_of_file(&self, clip: &Clip) -> Option<LaidArea> {
        let size = self.picture_size(clip.media_source()?)?;
        Some(LaidArea {
            center: MaskVector::ZERO,
            size,
        })
    }

    /// Кладёт клип на поверхность, за которой он едет. Ручки с ключами остаются при своих ключах.
    pub(super) fn lay_clip(
        &mut self,
        clip: ClipId,
        laying: Laying,
        area: LaidArea,
        at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let sights = self.sights_of(clip, knowledge);
        let known = self.clip(clip).ok_or(ClipOpError::ClipNotFound)?;
        let place = known
            .carry_at(at, &sights)
            .and_then(|carry| carry.flat_place())
            .ok_or(ClipOpError::FollowRejected)?;
        let is_sound = area.size.x > 0.0 && area.size.y > 0.0;
        if !is_sound {
            return Err(ClipOpError::FollowRejected);
        }
        let target = self.editable_clip_mut(clip)?;
        let laid = laid_style(&target.style, &place, laying, area);
        let mut style = target.style.clone();
        let is_free = |parameter| !target.keyframes.drives(parameter);
        // Сначала замок пропорций: пока он закрыт, высота повторяла бы ширину.
        if is_free(StyleParameter::Scale) && is_free(StyleParameter::ScaleY) {
            style.uniform_scale = laid.uniform_scale;
        }
        for parameter in super::tracking::PLACE_KNOBS {
            if is_free(parameter) {
                parameter.write(&mut style, parameter.read(&laid));
            }
        }
        let outcome = EditOutcome::of(target.style != style);
        target.style = style;
        Ok(outcome)
    }

    /// Только что привязанный клип ложится на поверхность, которую показали вместе с предметом.
    pub(super) fn lay_attached(
        &mut self,
        follower: Follower,
        area: LaidArea,
        at: Time,
        knowledge: &Knowledge,
    ) -> Result<EditOutcome, ClipOpError> {
        let Follower::Clip(clip) = follower else {
            // У ручек маски перспективы нет.
            return Ok(EditOutcome::Unchanged);
        };
        let target = self.editable_clip_mut(clip)?;
        if let Some(follow) = &mut target.follow {
            follow.surface = true;
        }
        self.lay_clip(clip, Laying::Inside, area, at, knowledge)
    }
}

/// Ручки, при которых прямоугольник `area` встаёт на плоское место поверхности.
fn laid_style(own: &ClipStyle, place: &Outline, laying: Laying, area: LaidArea) -> ClipStyle {
    let (across, down) = (place.size.x / area.size.x, place.size.y / area.size.y);
    let (across, down) = match laying {
        Laying::Fill => (across, down),
        Laying::Inside => {
            let whole = across.min(down) * INSIDE;
            (whole, whole)
        }
    };
    let mut laid = own.clone();
    laid.set_uniform_scale(laying == Laying::Inside);
    laid.set_scale_axes(across * 100.0, down * 100.0);
    laid.rotation = place.rotation;
    // Буквы субтитра стоят внизу кадра: на поверхность ложатся они, а не пустая середина.
    // У масштаба есть предел, поэтому берём тот, что получился.
    let aside = MaskVector::new(
        area.center.x * laid.scale_x() / 100.0,
        area.center.y * laid.scale_y() / 100.0,
    );
    laid.put_middle(place.center.minus(aside.turned(place.rotation)));
    laid
}

#[cfg(test)]
#[path = "lay_tests.rs"]
mod tests;
