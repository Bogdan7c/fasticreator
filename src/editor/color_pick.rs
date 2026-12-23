//! Диапазон маски по цвету, на который показали мышью: щелчок берёт похожие цвета, протяжка —
//! всё более далёкие. Окна и видеокарты здесь нет.
use crate::model::mask::{MaskParameter, MaskValues, WHOLE_CIRCLE};
use media_engine::color_range::{hue_degrees, saturation};
use media_engine::scopes::luma;

/// Слабее этого цвет считается серым: оттенка у него нет, и маска смотрит только на яркость.
const COLORLESS: f32 = 0.06;
/// Дуга от щелчка и сколько к ней добавляет самая длинная протяжка, в градусах.
const HUE_WIDTH: f32 = 30.0;
const HUE_GROWTH: f32 = 200.0;
/// Доли насыщенности самого цвета, с которых и до которых берёт щелчок.
const WEAKER: f32 = 0.45;
const STRONGER: f32 = 1.7;
/// Насколько ярче и темнее берёт щелчок и сколько добавляет протяжка.
const BRIGHTNESS: f32 = 0.2;
const LEVEL_GROWTH: f32 = 0.8;

/// Прямоугольный кусок цветового круга вместе с яркостью: во что целится одно нажатие.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Range {
    /// Середина и ширина дуги в градусах.
    hue: (f32, f32),
    /// Доли единицы, от и до.
    saturation: [f32; 2],
    brightness: [f32; 2],
}

/// Диапазон вокруг цвета `signal`. `reach` — протяжка от 0.0 до 1.0.
fn around(signal: [f32; 3], reach: f32) -> Range {
    let reach = reach.clamp(0.0, 1.0);
    let level = luma(signal);
    let spread = BRIGHTNESS + LEVEL_GROWTH * reach;
    let brightness = [level - spread, level + spread];
    let strength = saturation(signal);
    if strength < COLORLESS {
        return Range {
            hue: (0.0, WHOLE_CIRCLE),
            saturation: [0.0, COLORLESS * 2.0 + reach],
            brightness,
        };
    }
    Range {
        hue: (hue_degrees(signal), HUE_WIDTH + HUE_GROWTH * reach),
        saturation: [
            strength * WEAKER * (1.0 - reach),
            strength * STRONGER + reach,
        ],
        brightness,
    }
}

impl Range {
    fn of(values: &MaskValues) -> Self {
        let share = |parameter| values.get(parameter) / 100.0;
        Self {
            hue: (
                values.get(MaskParameter::Hue),
                values.get(MaskParameter::HueWidth),
            ),
            saturation: [
                share(MaskParameter::SaturationFrom),
                share(MaskParameter::SaturationTo),
            ],
            brightness: [
                share(MaskParameter::BrightnessFrom),
                share(MaskParameter::BrightnessTo),
            ],
        }
    }

    /// Наименьший диапазон, в который помещаются оба.
    fn with(self, other: Self) -> Self {
        let both = |[low, high]: [f32; 2], [from, to]: [f32; 2]| [low.min(from), high.max(to)];
        Self {
            hue: common_arc(self.hue, other.hue),
            saturation: both(self.saturation, other.saturation),
            brightness: both(self.brightness, other.brightness),
        }
    }

    /// Значения ручек: целые, как их набрал бы человек.
    fn values(self) -> Vec<(MaskParameter, f32)> {
        let percent = |share: f32| (share * 100.0).round().clamp(0.0, 100.0);
        let [weakest, strongest] = self.saturation.map(percent);
        let [darkest, brightest] = self.brightness.map(percent);
        vec![
            (MaskParameter::Hue, self.hue.0.round().rem_euclid(360.0)),
            (
                MaskParameter::HueWidth,
                self.hue.1.round().min(WHOLE_CIRCLE),
            ),
            (MaskParameter::SaturationFrom, weakest),
            (MaskParameter::SaturationTo, strongest),
            (MaskParameter::BrightnessFrom, darkest),
            (MaskParameter::BrightnessTo, brightest),
        ]
    }
}

/// Дуга, которая накрывает обе; из двух путей по кругу — короткий.
fn common_arc((center, width): (f32, f32), (other, other_width): (f32, f32)) -> (f32, f32) {
    let away = (other - center + 180.0).rem_euclid(360.0) - 180.0;
    let start = (-width / 2.0).min(away - other_width / 2.0);
    let end = (width / 2.0).max(away + other_width / 2.0);
    if end - start >= WHOLE_CIRCLE {
        return (center, WHOLE_CIRCLE);
    }
    (center + (start + end) / 2.0, end - start)
}

/// Что делать с диапазоном, который у маски уже есть.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickMode {
    Replace,
    /// Взять ещё и этот цвет.
    Extend,
}

/// Ручки маски после нажатия на цвет `signal`. `before` — какими они были до нажатия.
pub fn picked_range(
    before: &MaskValues,
    signal: [f32; 3],
    reach: f32,
    mode: PickMode,
) -> Vec<(MaskParameter, f32)> {
    let picked = around(signal, reach);
    let known = Range::of(before);
    // Новая маска пропускает всё: добавлять к ней нечего.
    let is_new = known == Range::of(&MaskValues::default());
    match mode {
        PickMode::Extend if !is_new => known.with(picked),
        PickMode::Extend | PickMode::Replace => picked,
    }
    .values()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SKIN: [f32; 3] = [0.75, 0.55, 0.45];
    const SKY: [f32; 3] = [0.35, 0.55, 0.85];

    fn wear(values: Vec<(MaskParameter, f32)>) -> MaskValues {
        let set = |all: MaskValues, (parameter, value)| all.with(parameter, value);
        values.into_iter().fold(MaskValues::default(), set)
    }

    fn pick(before: &MaskValues, signal: [f32; 3], reach: f32, mode: PickMode) -> MaskValues {
        wear(picked_range(before, signal, reach, mode))
    }

    fn holds(values: &MaskValues, signal: [f32; 3]) -> bool {
        let range = Range::of(values);
        let away = (hue_degrees(signal) - range.hue.0 + 180.0).rem_euclid(360.0) - 180.0;
        let inside = |[low, high]: [f32; 2], value: f32| (low..=high).contains(&value);
        away.abs() <= range.hue.1 / 2.0
            && inside(range.saturation, saturation(signal))
            && inside(range.brightness, luma(signal))
    }

    #[test]
    fn a_click_takes_the_colour_and_not_a_foreign_one() {
        let start = MaskValues::default();
        let skin = pick(&start, SKIN, 0.0, PickMode::Replace);
        assert!(holds(&skin, SKIN) && !holds(&skin, SKY));
        // Чем дальше протянули, тем больше цветов.
        let widths = [0.0, 0.3, 1.0]
            .map(|reach| pick(&start, SKIN, reach, PickMode::Replace).get(MaskParameter::HueWidth));
        assert!(widths.is_sorted() && widths[2] > 200.0, "{widths:?}");
    }

    #[test]
    fn shift_adds_a_colour_and_a_plain_click_starts_anew() {
        let start = MaskValues::default();
        let skin = pick(&start, SKIN, 0.0, PickMode::Extend);
        assert!(!holds(&skin, SKY), "к пустой маске добавлять нечего");
        let both = pick(&skin, SKY, 0.0, PickMode::Extend);
        assert!(holds(&both, SKIN) && holds(&both, SKY));
        let sky = pick(&both, SKY, 0.0, PickMode::Replace);
        assert!(holds(&sky, SKY) && !holds(&sky, SKIN));
    }

    #[test]
    fn gray_is_chosen_by_brightness_alone() {
        let gray = pick(&MaskValues::default(), [0.5; 3], 0.0, PickMode::Replace);
        assert_eq!(gray.get(MaskParameter::HueWidth), WHOLE_CIRCLE);
        assert!(holds(&gray, [0.5; 3]) && !holds(&gray, [0.95; 3]) && !holds(&gray, SKY));
    }

    #[test]
    fn arcs_join_through_red_by_the_short_way() {
        let (center, width) = common_arc((350.0, 20.0), (15.0, 10.0));
        assert_eq!((center, width), (360.0, 40.0));
        assert_eq!(common_arc((0.0, 200.0), (180.0, 200.0)).1, WHOLE_CIRCLE);
    }
}
