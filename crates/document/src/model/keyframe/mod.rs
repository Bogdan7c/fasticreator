//! Ключевые кадры: какие ручки клипа анимируются и как считается их значение.
//!
//! Время ключа отсчитывается от левого края клипа. Инспектор, просмотр и движок спрашивают
//! значение здесь, своих правил плавности у них нет.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `curve` | Плавность между двумя ключами |
//! | `settled` | Значение ручки в нужный момент: своё или из ключей, в её пределах |
//! | `path`, `path_point` | Путь клипа по кадру: форма линии отдельно от скорости |
//! | `axes` | Место одной ручкой или двумя и перевод между ними |
//! | `clip_keys` | Ключи вида клипа: числовые ручки вместе с путём |
//! | `spring` | Пружина с одной ручкой |
//! | `repeat` | Повтор ключей после последнего |
//! | `graph` | Ход ручки как график: высота, скорость, усы |
//! | `any` | Дорожка, о значениях которой спрашивающий ничего не знает |
//! | `knob_keys` | Правка ключей тех ручек, у которых есть описание |
//! | `parameters` | Ключи и связи всех ручек одного владельца |
//! | `recorded` | Движение, снятое образцами, превращается в ключи |
//! | `track` | Ключи одной ручки: правка, вычисление, разрез вместе с клипом |
mod any;
mod axes;
mod clip_keys;
mod curve;
mod fit;
mod graph;
mod knob_keys;
mod parameters;
mod path;
mod path_point;
pub(crate) mod recorded;
mod repeat;
mod settled;
mod spring;
mod track;

use super::copies::{self, CopiesKnob};
use super::pins::PinKnob;
use super::repaint::Repaint;
use super::simulation::ParticleKnob;
pub(crate) use any::TrackEdit;
pub use any::{ShownKey, TrackRef};
pub use clip_keys::ClipKeyframes;
pub use curve::{Curve, CurveHandle, Easing, EasingPreset};
pub use graph::{Graph, Height, OtherHandle, Pull, Tip};
pub use knob_keys::KnobKeyframes;
pub(crate) use knob_keys::changes_smoothly;
pub use parameters::ParameterTracks;
pub use path::{MotionPath, OtherWhisker};
pub use path_point::{Bend, PathPoint, Whisker};
pub use repeat::{Cycle, Heading, Repeat, RepeatWay};
pub use settled::settled;
pub use spring::Spring;
pub use track::{KeyValue, Keyframe, KeyframeTrack, TimeShift};
pub(crate) use track::{RepeatedKeys, Retime};

use formula::Repeats;
use property::{Id, Knob};

use crate::model::physics::PhysicsKnob;
use crate::model::{
    clip_style::{ClipStyle, CropEdge, CropInsets},
    ids::{EffectId, MaskId},
    knobs::{self, Number},
    mask::MaskParameter,
    text::TextParameter,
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
    Volume,
}

essence::essence! {
    enum StyleParameter {
        PositionX, PositionY, Scale, ScaleY, Rotation, Opacity, CropLeft, CropRight, CropTop,
        CropBottom, Volume,
    }
}

/// Подрезка хранится долями, а в ручках и ключах живёт в процентах.
const PERCENT: f32 = 100.0;

impl StyleParameter {
    pub const ALL: [Self; 11] = [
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
        Self::Volume,
    ];

    /// Две оси места. Пока их не развели, вместо них анимируется путь.
    pub const PLACE: [Self; 2] = [Self::PositionX, Self::PositionY];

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
            Self::Volume => style.volume = value,
            // Края подрезки записаны выше.
            Self::CropLeft | Self::CropRight | Self::CropTop | Self::CropBottom => {}
        }
    }

    /// Название, единица, ход ползунка и пределы.
    pub fn described(self) -> &'static Number {
        &knobs::CLIP[self as usize]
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

/// Значение свойства в единицах ползунка. Двойной точности хватает, чтобы доля подрезки пережила перевод в проценты и
/// обратно до последнего знака: клип, который потянули и вернули, остаётся точно прежним.
pub(in crate::model) fn exact_value(parameter: StyleParameter, style: &ClipStyle) -> f64 {
    match parameter.crop_edge() {
        Some(edge) => f64::from(style.crop().edge(edge)) * f64::from(PERCENT),
        None => f64::from(parameter.read(style)),
    }
}

/// Ставит свойствам `style` новые числа. Края подрезки и здесь встают вместе.
pub(in crate::model) fn write_parameters(style: &mut ClipStyle, values: &[(StyleParameter, f64)]) {
    let mut crop = CropEdges::of(style);
    let mut is_cropped = false;
    for (parameter, value) in values {
        match parameter.crop_edge() {
            Some(edge) => {
                crop.set(edge, (value / f64::from(PERCENT)) as f32);
                is_cropped = true;
            }
            None => parameter.write(style, *value as f32),
        }
    }
    // Нетронутую подрезку незачем и пересчитывать: у неё сошлись бы не все знаки.
    if is_cropped {
        style.set_crop(crop.insets());
    }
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
    /// Место клипа одной ручкой: её ключи — точки пути.
    Position,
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
    /// Ручка фигуры по её постоянному имени.
    Shape(Id),
    /// Цвет графики: имя ручки — сам цвет, каким он лежит внутри.
    Paint(Id),
    /// Ручка булавок: у каждой булавки свои, имя складывается из её номера.
    Pin(Id),
    /// Ручка копий клипа.
    Copies(Id),
    /// Ручка частиц или их силы.
    Simulation(Id),
    /// Ручка физики клипа.
    Physics(Id),
    /// Ручка графики, вынесенная наружу: у каждой копии она стоит по-своему.
    Outside(Id),
    /// Ручка инструмента: ключи у клипа свои, а постоянное значение — у самого инструмента, одно на все его клипы.
    Instrument(Id),
}

essence::essence! {
    enum KeyframeParameter {
        Position, Style(part), Effect { effect, key }, Mask { mask, parameter }, Text(part),
        Shape(part), Paint(part), Pin(part), Copies(part), Simulation(part), Physics(part),
        Outside(part), Instrument(part),
    }
}

impl KeyframeParameter {
    /// Можно ли повторять ключи этой ручки. Позы контура лежат отдельно от ключей, а линию громкости
    /// правят своими отрезками: обе повтора не понимают.
    pub fn can_repeat(self) -> bool {
        !matches!(
            self,
            Self::Style(StyleParameter::Volume)
                | Self::Mask {
                    parameter: MaskParameter::Path,
                    ..
                }
        )
    }
}

impl KeyframeParameter {
    /// Своё ли значение у каждой копии клипа, если ручку ведёт формула.
    pub fn repeats(self) -> Repeats {
        match self {
            Self::Copies(key) if CopiesKnob::is_each(key) => Repeats::PerCopy,
            _ => Repeats::Once,
        }
    }

    /// Может ли эту ручку вести другая. Громкость правят своей линией, а формы контура никто, кроме него,
    /// не знает.
    pub fn can_be_led(self) -> bool {
        self.can_repeat()
    }

    /// Описание ручки клипа, маски или титра. Ручки эффекта, фигуры, инструмента и графики описывают они сами.
    pub fn knob(self) -> Option<&'static Knob> {
        match self {
            Self::Style(parameter) => Some(parameter.described().knob()),
            Self::Mask { parameter, .. } => Some(parameter.described().knob()),
            Self::Text(parameter) => Some(parameter.described().knob()),
            Self::Position => Some(&knobs::POSITION),
            Self::Paint(key) => Repaint::knob(key),
            Self::Pin(key) => PinKnob::from_id(key).map(PinKnob::knob),
            Self::Copies(key) => copies::described(key),
            Self::Simulation(key) => ParticleKnob::any(key),
            Self::Physics(key) => PhysicsKnob::described(key),
            Self::Effect { .. } | Self::Shape(_) | Self::Outside(_) | Self::Instrument(_) => None,
        }
    }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::time::Time;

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
            keys.numbers_mut()
                .upsert(parameter, Time::ZERO, 0.0)
                .unwrap();
            keys.numbers_mut().upsert(parameter, second, value).unwrap();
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
            keys.numbers_mut().upsert(edge, Time::ZERO, from).unwrap();
            keys.numbers_mut().upsert(edge, second, to).unwrap();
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
