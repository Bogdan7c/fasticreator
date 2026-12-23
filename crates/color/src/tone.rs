//! Показ яркого: свет сильнее белого листа, который экран показать не может.
use crate::{Rgb, WORKING};

/// Белый лист в HDR по ITU-R BT.2408. Внутри программы это единица.
pub const REFERENCE_WHITE_NITS: f64 = 203.0;
/// Яркость, которая на обычном экране становится самым белым. Столько же даёт экран,
/// для которого описан HLG.
pub const HDR_PEAK_NITS: f64 = 1000.0;
/// Свет до этой доли белого кривая не трогает: средние тона и кожа остаются как снято.
pub const KNEE: f64 = 0.6;

/// Как свет источника укладывается в экран. У обычного видео и у HDR это разные кривые:
/// одно уже было уложено до нас, другое укладываем мы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// Свет, который становится самым белым на экране.
    peak: f64,
    /// Что считать яркостью цвета: 0 — его сильнейший канал, 1 — настоящую яркость.
    luminance_share: f64,
}

impl Tone {
    /// Обычное видео, титры и готовый холст. Чистый красный экрана — это краска: по одному
    /// сильнейшему каналу логотип оказался бы лампой в пять раз ярче бумаги.
    pub const SCREEN: Self = Self {
        peak: HDR_PEAK_NITS / REFERENCE_WHITE_NITS,
        luminance_share: 0.5,
    };
    /// HDR. Искры и неон здесь и правда ярче бумаги; сильнейший канал сохраняет их цвет.
    pub const HDR: Self = Self {
        luminance_share: 0.0,
        ..Self::SCREEN
    };

    pub const fn peak(self) -> f64 {
        self.peak
    }

    pub const fn luminance_share(self) -> f64 {
        self.luminance_share
    }

    fn brightness(self, color: Rgb) -> f64 {
        let strongest = color[0].max(color[1]).max(color[2]);
        let luminance = WORKING.luminance(color);
        strongest + (luminance - strongest) * self.luminance_share
    }

    /// Крутизна изгиба. С такой кривая отходит от прямой без излома.
    fn bend(self) -> f64 {
        (self.peak - KNEE) / (1.0 - KNEE)
    }

    /// Укладывает свет в видимый предел: белый не ярче единицы. Меняется только сила, оттенок
    /// остаётся; отдельный канал насыщенного цвета может выйти за единицу.
    pub fn compress(self, color: Rgb) -> Rgb {
        let top = self.brightness(color);
        if top <= KNEE {
            return color;
        }
        let over = ((top - KNEE) / (self.peak - KNEE)).min(1.0);
        let squeezed =
            KNEE + (1.0 - KNEE) * over * self.bend() / (1.0 + over * (self.bend() - 1.0));
        color.map(|value| value * squeezed / top)
    }

    /// Обратна [`Tone::compress`]: возвращает уложенному цвету запас яркости.
    pub fn restore(self, color: Rgb) -> Rgb {
        let top = self.brightness(color);
        if top <= KNEE {
            return color;
        }
        let share = ((top - KNEE) / (1.0 - KNEE)).min(1.0);
        let light = KNEE + (self.peak - KNEE) * share / (self.bend() - share * (self.bend() - 1.0));
        color.map(|value| value * light / top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONES: [Tone; 2] = [Tone::SCREEN, Tone::HDR];

    #[test]
    fn bright_light_fits_the_screen_and_comes_back() {
        for tone in TONES {
            assert_eq!(tone.compress([0.6, 0.18, 0.0]), [0.6, 0.18, 0.0]);
            assert!((tone.compress([tone.peak; 3])[0] - 1.0).abs() < 1e-12);
            for step in 0..=100 {
                let light = [tone.peak * f64::from(step) / 100.0, 0.3, 0.05];
                let screen = tone.compress(light);
                assert!(tone.brightness(screen) <= 1.0 + 1e-12);
                for (back, light) in tone.restore(screen).into_iter().zip(light) {
                    assert!((back - light).abs() < 1e-9, "{back} вместо {light}");
                }
            }
        }
    }

    #[test]
    fn red_paint_is_not_a_lamp_but_a_red_lamp_keeps_its_colour() {
        let paint = Tone::SCREEN.restore([1.0, 0.0, 0.0])[0];
        assert!((paint - 1.0).abs() < 0.02, "{paint}");
        let lamp = Tone::HDR.compress([4.0, 1.0, 0.2]);
        assert!(lamp[0] <= 1.0 && (lamp[0] / lamp[1] - 4.0).abs() < 1e-12);
    }

    /// Ярче входит — ярче выходит, а у начала изгиба нет излома.
    #[test]
    fn the_curve_is_smooth() {
        for tone in TONES {
            let shown = |light: f64| tone.compress([light; 3])[0];
            let mut previous = 0.0;
            for step in 1..=1000 {
                let next = shown(tone.peak * f64::from(step) / 1000.0);
                assert!(next > previous);
                previous = next;
            }
            let slope = (shown(KNEE + 1e-6) - shown(KNEE)) / 1e-6;
            assert!((slope - 1.0).abs() < 1e-4, "{slope}");
        }
    }
}
