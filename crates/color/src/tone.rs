//! Показ яркого: свет сильнее белого листа, который экран показать не может.
use crate::{BT2020, Primaries, Rgb, SCREEN_GAMMA, WORKING, conversion};

/// Белый лист в HDR по ITU-R BT.2408. Внутри программы это единица.
pub const REFERENCE_WHITE_NITS: f64 = 203.0;
/// Яркость, которая на обычном экране становится самым белым. Столько же даёт экран,
/// для которого описан HLG.
pub const HDR_PEAK_NITS: f64 = 1000.0;
/// Свет до этой доли белого кривая не трогает: средние тона и кожа остаются как снято.
pub const KNEE: f64 = 0.6;

// Показ съёмки в Log: свет `x` становится `(x^c / (x^c + m))^p`. Числа подобраны под серую шкалу
// официальных таблиц ARRI (LogC3 и LogC4), Fujifilm (F-Log2) и DJI (D-Log) для обычного экрана:
// они сходятся между собой, а кривая отходит от их середины не больше чем на 0,015 сигнала.
pub const FILM_CONTRAST: f64 = 0.94;
pub const FILM_MIDDLE: f64 = 0.43;
pub const FILM_POWER: f64 = 0.81 * SCREEN_GAMMA;
/// Кривая плёнки считается по каналам этих основных цветов. Тогда самый яркий цветной свет сам
/// уходит в белый, как в таблицах производителей: в светах это втрое ближе к ним, чем сжатие
/// без изменения оттенка.
pub const FILM_PRIMARIES: Primaries = BT2020;
/// Насыщенность канала — насколько он слабее самого сильного: 1 — его нет совсем, больше
/// единицы — цвет вне охвата экрана. Съёмка камеры почти всегда выходит за охват, и обрезка на
/// единице дала бы рябь на тёмном красном. Поэтому насыщенность от первого числа до второго
/// плавно укладывается в промежуток от первого до единицы.
pub const FILM_VIVID: f64 = 0.8;
pub const FILM_VIVID_LIMIT: f64 = 1.3;
/// Насколько круто гнётся насыщенность, чтобы [`FILM_VIVID_LIMIT`] попал ровно в единицу.
pub const FILM_VIVID_BEND: f64 =
    (FILM_VIVID_LIMIT - FILM_VIVID) * (1.0 - FILM_VIVID) / (FILM_VIVID_LIMIT - 1.0);

/// Форма кривой показа.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    /// Средние тона как есть, сжимается только яркое: картинку уже готовили для экрана.
    Knee,
    /// Плёнка: сцена шире экрана, поэтому сжимаются и света, и тени, каждый канал сам по себе.
    Film,
}

/// Как свет источника укладывается в экран. У обычного видео, HDR и съёмки в Log это разные
/// кривые: одно уже было уложено до нас, другое укладываем мы.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tone {
    /// Свет, который становится самым белым на экране.
    peak: f64,
    /// Что считать яркостью цвета: 0 — его сильнейший канал, 1 — настоящую яркость. Плёнке не нужно.
    luminance_share: f64,
    shape: Shape,
}

impl Tone {
    /// Обычное видео, титры и готовый холст. Чистый красный экрана — это краска: по одному
    /// сильнейшему каналу логотип оказался бы лампой в пять раз ярче бумаги.
    pub const SCREEN: Self = Self {
        peak: HDR_PEAK_NITS / REFERENCE_WHITE_NITS,
        luminance_share: 0.5,
        shape: Shape::Knee,
    };
    /// HDR. Искры и неон здесь и правда ярче бумаги; сильнейший канал сохраняет их цвет.
    pub const HDR: Self = Self {
        luminance_share: 0.0,
        ..Self::SCREEN
    };

    /// Съёмка в Log: `clip` — самый яркий свет, который помещается в её кривую.
    pub const fn camera(clip: f64) -> Self {
        Self {
            peak: clip,
            luminance_share: 0.0,
            shape: Shape::Film,
        }
    }

    pub const fn peak(self) -> f64 {
        self.peak
    }

    pub const fn luminance_share(self) -> f64 {
        self.luminance_share
    }

    pub const fn is_film(self) -> bool {
        matches!(self.shape, Shape::Film)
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

    /// Укладывает свет в видимый предел: белый не ярче единицы. Отдельный канал насыщенного
    /// цвета может выйти за единицу или остаться отрицательным.
    pub fn compress(self, color: Rgb) -> Rgb {
        if self.is_film() {
            let shown = per_channel(color, |light| film(light.min(self.peak)) / film(self.peak));
            return bend_vividness(shown, |over| over / (1.0 + over / FILM_VIVID_BEND));
        }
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
        if self.is_film() {
            let vivid = bend_vividness(color, |over| {
                // Насыщенность готового кадра не бывает больше единицы.
                let over = over.min(1.0 - FILM_VIVID);
                over / (1.0 - over / FILM_VIVID_BEND)
            });
            return per_channel(vivid, |shown| unfilm(shown.min(1.0) * film(self.peak)));
        }
        let top = self.brightness(color);
        if top <= KNEE {
            return color;
        }
        let share = ((top - KNEE) / (1.0 - KNEE)).min(1.0);
        let light = KNEE + (self.peak - KNEE) * share / (self.bend() - share * (self.bend() - 1.0));
        color.map(|value| value * light / top)
    }
}

fn film(light: f64) -> f64 {
    let bent = light.powf(FILM_CONTRAST);
    (bent / (bent + FILM_MIDDLE)).powf(FILM_POWER)
}

/// Обратна `film`.
fn unfilm(shown: f64) -> f64 {
    let share = shown.powf(1.0 / FILM_POWER);
    (FILM_MIDDLE * share / (1.0 - share)).powf(1.0 / FILM_CONTRAST)
}

/// Меняет насыщенность каналов там, где она больше [`FILM_VIVID`]; `curve` получает излишек.
fn bend_vividness(color: Rgb, curve: impl Fn(f64) -> f64) -> Rgb {
    let strongest = color[0].max(color[1]).max(color[2]);
    if strongest <= 0.0 {
        return color;
    }
    color.map(|value| {
        let over = (strongest - value) / strongest - FILM_VIVID;
        if over <= 0.0 {
            return value;
        }
        strongest * (1.0 - FILM_VIVID - curve(over))
    })
}

/// Применяет кривую к каждому каналу [`FILM_PRIMARIES`]. Отрицательные каналы — цвета вне
/// охвата — идут по ней же с обратным знаком.
fn per_channel(color: Rgb, curve: impl Fn(f64) -> f64) -> Rgb {
    let bent = conversion(WORKING, FILM_PRIMARIES)
        .apply(color)
        .map(|value| curve(value.abs()).copysign(value));
    conversion(FILM_PRIMARIES, WORKING).apply(bent)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TONES: [Tone; 4] = [
        Tone::SCREEN,
        Tone::HDR,
        Tone::camera(7.3),
        Tone::camera(470.0),
    ];

    #[test]
    fn bright_light_fits_the_screen_and_comes_back() {
        for tone in TONES {
            assert!((tone.compress([tone.peak; 3])[0] - 1.0).abs() < 1e-12);
            for step in 0..=100 {
                let light = [tone.peak * f64::from(step) / 100.0, 0.3, 0.05];
                let screen = tone.compress(light);
                if !tone.is_film() {
                    assert!(tone.brightness(screen) <= 1.0 + 1e-12);
                }
                for (back, light) in tone.restore(screen).into_iter().zip(light) {
                    assert!(
                        (back - light).abs() < 1e-9 * tone.peak,
                        "{back} вместо {light}"
                    );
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

    #[test]
    fn midtones_of_finished_video_stay_as_they_were() {
        for tone in [Tone::SCREEN, Tone::HDR] {
            assert_eq!(tone.compress([0.6, 0.18, 0.0]), [0.6, 0.18, 0.0]);
        }
    }

    /// Очень яркий цветной свет в съёмке камеры становится почти белым, а обычный — нет.
    #[test]
    fn camera_lights_burn_towards_white() {
        let shown = |light: f64| {
            let color = Tone::camera(50.0).compress([light, light * 0.4, light * 0.1]);
            color[2] / color[0]
        };
        assert!(shown(0.18) < 0.1, "{}", shown(0.18));
        assert!(shown(40.0) > 0.7, "{}", shown(40.0));
    }

    /// Рядом стоящие оттенки у края охвата экрана не расходятся: иначе шум камеры виден рябью.
    #[test]
    fn vivid_camera_colours_do_not_sparkle() {
        let tone = Tone::camera(50.0);
        let green = |light: f64| crate::to_screen([0.12, light, 0.01], tone)[1];
        for step in -20..20 {
            let light = f64::from(step) * 0.0005;
            let jump = green(light + 0.0005) - green(light);
            assert!((0.0..0.02).contains(&jump), "{light}: {jump}");
        }
    }

    /// Серая шкала через две ступени от -4 до +4: середина официальных таблиц производителей.
    #[test]
    fn log_looks_like_the_manufacturers_show_it() {
        let published = [0.056, 0.166, 0.402, 0.676, 0.888];
        for (stops, expected) in [-4.0, -2.0, 0.0, 2.0, 4.0_f64].into_iter().zip(published) {
            let light = 0.18 * stops.exp2();
            let shown = crate::encode(Tone::camera(50.0).compress([light; 3])[1]);
            assert!(
                (shown - expected).abs() < 0.02,
                "{stops}: {shown} вместо {expected}"
            );
        }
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
        }
        for tone in [Tone::SCREEN, Tone::HDR] {
            let shown = |light: f64| tone.compress([light; 3])[0];
            let slope = (shown(KNEE + 1e-6) - shown(KNEE)) / 1e-6;
            assert!((slope - 1.0).abs() < 1e-4, "{slope}");
        }
    }
}
