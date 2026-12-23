//! Ключевые кадры: какие ручки клипа анимируются и как считается их значение.
//!
//! Время ключа отсчитывается от левого края клипа. Инспектор, просмотр и движок спрашивают
//! значение здесь, своих правил плавности у них нет.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `curve` | Плавность между двумя ключами |
//! | `any` | Дорожка, о значениях которой спрашивающий ничего не знает |
//! | `track` | Ключи одной ручки: правка, вычисление, разрез вместе с клипом |
mod any;
mod curve;
mod track;

pub(crate) use any::TrackEdit;
pub use any::{ShownKey, TrackRef};
pub use curve::{Curve, CurveHandle, Easing, EasingPreset};
pub use track::{KeyValue, Keyframe, KeyframeTrack, ParameterTracks};

use effect_catalog::Id;

use crate::model::{
    clip_style::{ClipStyle, CropEdge, CropInsets},
    ids::{EffectId, MaskId},
    mask::MaskParameter,
    text::TextParameter,
    time::Time,
};

/// Анимируемое свойство вида клипа. Порядок — порядок показа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum StyleParameter {
    PositionX,
    PositionY,
    /// Масштаб по X; с закрытыми пропорциями он же задаёт обе оси.
    Scale,
    /// Действует, только когда пропорции открыты.
    ScaleY,
    Rotation,
    Opacity,
    CropLeft,
    CropRight,
    CropTop,
    CropBottom,
    Exposure,
    Saturation,
    Volume,
}

/// Подрезка хранится долями, а в ручках и ключах живёт в процентах.
const PERCENT: f32 = 100.0;

impl StyleParameter {
    pub const ALL: [Self; 13] = [
        Self::PositionX,
        Self::PositionY,
        Self::Scale,
        Self::ScaleY,
        Self::Rotation,
        Self::Opacity,
        Self::CropLeft,
        Self::CropRight,
        Self::CropTop,
        Self::CropBottom,
        Self::Exposure,
        Self::Saturation,
        Self::Volume,
    ];

    const fn crop_edge(self) -> Option<CropEdge> {
        match self {
            Self::CropLeft => Some(CropEdge::Left),
            Self::CropRight => Some(CropEdge::Right),
            Self::CropTop => Some(CropEdge::Top),
            Self::CropBottom => Some(CropEdge::Bottom),
            _ => None,
        }
    }

    pub fn read(self, style: &ClipStyle) -> f32 {
        if let Some(edge) = self.crop_edge() {
            return style.crop().edge(edge) * PERCENT;
        }
        match self {
            Self::PositionX => style.pos_x,
            Self::PositionY => style.pos_y,
            Self::Scale => style.scale_x(),
            Self::ScaleY => style.scale_y(),
            Self::Rotation => style.rotation,
            Self::Opacity => style.opacity,
            Self::Exposure => style.exposure,
            Self::Saturation => style.saturation,
            Self::Volume => style.volume,
            // Края подрезки прочитаны выше.
            Self::CropLeft | Self::CropRight | Self::CropTop | Self::CropBottom => 0.0,
        }
    }

    pub fn write(self, style: &mut ClipStyle, value: f32) {
        if let Some(edge) = self.crop_edge() {
            style.set_crop(style.crop().with_edge(edge, value / PERCENT));
            return;
        }
        match self {
            Self::PositionX => style.pos_x = value,
            Self::PositionY => style.pos_y = value,
            Self::Scale => style.set_scale_axes(value, style.scale_y()),
            Self::ScaleY => style.set_scale_axes(style.scale_x(), value),
            Self::Rotation => style.rotation = value,
            Self::Opacity => style.opacity = value,
            Self::Exposure => style.exposure = value,
            Self::Saturation => style.saturation = value,
            Self::Volume => style.volume = value,
            // Края подрезки записаны выше.
            Self::CropLeft | Self::CropRight | Self::CropTop | Self::CropBottom => {}
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::PositionX => "Position X",
            Self::PositionY => "Position Y",
            Self::Scale => "Scale",
            Self::ScaleY => "Scale Y",
            Self::Rotation => "Rotation",
            Self::Opacity => "Opacity",
            Self::CropLeft => "Crop left",
            Self::CropRight => "Crop right",
            Self::CropTop => "Crop top",
            Self::CropBottom => "Crop bottom",
            Self::Exposure => "Exposure",
            Self::Saturation => "Saturation",
            Self::Volume => "Volume",
        }
    }
}

/// Возвращает перечисленным свойствам `style` точные значения из `source`.
///
/// Подрезка возвращается целиком: края упираются друг в друга, и по одному они не встали бы
/// на место.
pub fn restore_parameters(
    style: &mut ClipStyle,
    source: &ClipStyle,
    parameters: impl IntoIterator<Item = StyleParameter>,
) {
    let mut crop = CropEdges::of(style);
    for parameter in parameters {
        match parameter.crop_edge() {
            Some(edge) => crop.set(edge, source.crop().edge(edge)),
            None => parameter.write(style, parameter.read(source)),
        }
    }
    style.set_crop(crop.insets());
}

/// Края подрезки, которые ещё не проверены друг против друга.
struct CropEdges {
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
}

impl CropEdges {
    const fn of(style: &ClipStyle) -> Self {
        let crop = style.crop();
        Self {
            left: crop.left(),
            right: crop.right(),
            top: crop.top(),
            bottom: crop.bottom(),
        }
    }

    const fn set(&mut self, edge: CropEdge, value: f32) {
        match edge {
            CropEdge::Left => self.left = value,
            CropEdge::Right => self.right = value,
            CropEdge::Top => self.top = value,
            CropEdge::Bottom => self.bottom = value,
        }
    }

    fn insets(self) -> CropInsets {
        CropInsets::new(self.left, self.right, self.top, self.bottom)
    }
}

/// Адрес любой анимируемой ручки внутри клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KeyframeParameter {
    Style(StyleParameter),
    /// Ручка одного эффекта клипа; `key` — её постоянное имя.
    Effect {
        effect: EffectId,
        key: Id,
    },
    /// Ручка маски клипа или его эффекта.
    Mask {
        mask: MaskId,
        parameter: MaskParameter,
    },
    /// Ручка титра.
    Text(TextParameter),
}

impl From<StyleParameter> for KeyframeParameter {
    fn from(parameter: StyleParameter) -> Self {
        Self::Style(parameter)
    }
}

/// Почему ключ не изменился.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyframeError {
    /// Локальное время не может лежать до начала клипа.
    NegativeTime,
    /// В этот момент уже стоит другой ключ.
    PositionTaken,
    /// Ключа больше нет: например, его убрала отмена.
    KeyNotFound,
    /// Момент лежит после конца клипа.
    OutsideClip,
    /// Не число или бесконечность.
    NotFiniteValue,
    /// У клипа нет такой ручки, или она не анимируется.
    ParameterNotAnimated,
}

/// Ключи вида клипа.
pub type ClipKeyframes = ParameterTracks<StyleParameter>;

impl ClipKeyframes {
    /// Вид клипа в момент `at`: постоянные свойства и значения анимированных.
    pub fn evaluate_style(&self, constant: &ClipStyle, at: Time) -> ClipStyle {
        let mut style = constant.clone();
        // Края подрезки ставятся вместе: по одному они упирались бы в прежнее место соседа.
        let mut crop = None;
        for (parameter, track) in self.iter() {
            let Some(value) = track.evaluate(at) else {
                continue;
            };
            match parameter.crop_edge() {
                Some(edge) => crop
                    .get_or_insert_with(|| CropEdges::of(constant))
                    .set(edge, value / PERCENT),
                None => parameter.write(&mut style, value),
            }
        }
        if let Some(crop) = crop {
            style.set_crop(crop.insets());
        }
        style
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Каждое свойство читается и пишется своё: перепутанные поля сломали бы анимацию молча.
    #[test]
    fn every_style_parameter_reads_back_what_it_wrote() {
        let mut style = ClipStyle::default();
        style.set_uniform_scale(false);
        for (index, parameter) in StyleParameter::ALL.into_iter().enumerate() {
            parameter.write(&mut style, 11.0 + index as f32);
        }
        for (index, parameter) in StyleParameter::ALL.into_iter().enumerate() {
            let value = parameter.read(&style);
            assert!((value - 11.0 - index as f32).abs() < 1e-3, "{parameter:?}");
        }
    }

    #[test]
    fn animated_properties_move_and_the_rest_stays() {
        let mut keys = ClipKeyframes::default();
        let second = Time::try_from_secs_f64(1.0).unwrap();
        for (parameter, value) in [
            (StyleParameter::Scale, 50.0),
            (StyleParameter::CropLeft, 30.0),
        ] {
            keys.upsert(parameter, Time::ZERO, 0.0).unwrap();
            keys.upsert(parameter, second, value).unwrap();
        }
        let constant = ClipStyle {
            pos_x: 12.0,
            ..ClipStyle::default()
        };
        let shown = keys.evaluate_style(&constant, second);
        assert_eq!((shown.scale_x(), shown.scale_y()), (50.0, 50.0));
        assert!((shown.crop().left() - 0.3).abs() < 1e-6);
        assert_eq!(shown.pos_x, 12.0);
    }

    /// Окно подрезки едет через весь кадр: края меняются местами, не цепляясь друг за друга.
    #[test]
    fn crop_edges_animate_together() {
        let second = Time::try_from_secs_f64(1.0).unwrap();
        let mut keys = ClipKeyframes::default();
        for (edge, from, to) in [
            (StyleParameter::CropLeft, 0.0, 80.0),
            (StyleParameter::CropRight, 90.0, 10.0),
        ] {
            keys.upsert(edge, Time::ZERO, from).unwrap();
            keys.upsert(edge, second, to).unwrap();
        }
        let mut constant = ClipStyle::default();
        constant.set_crop(CropInsets::new(0.0, 0.9, 0.0, 0.0));
        let shown = keys.evaluate_style(&constant, second);
        assert!((shown.crop().left() - 0.8).abs() < 1e-6);
        assert!((shown.crop().right() - 0.1).abs() < 1e-6);
        let mut restored = shown;
        let edges = [StyleParameter::CropLeft, StyleParameter::CropRight];
        restore_parameters(&mut restored, &constant, edges);
        assert_eq!(restored, constant, "возврат точный, до последнего знака");
    }
}
