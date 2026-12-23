//! Кривые Log: как камера упаковала свет в числа файла.
//!
//! Все опубликованные кривые устроены одинаково: логарифм для света и отдельная ветвь для теней.
//! Поэтому здесь одна формула, а камеры различаются числами. Свет на выходе — доля от
//! полностью белой поверхности: серая карта — 0,18, лампы и небо — больше единицы.

/// Одна кривая. Сигнал `s` выше `cut` — это свет `exp(rate * s + shift) - lift`, ниже — ветвь
/// теней `(gain * s) ^ power + offset`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LogCurve {
    pub rate: f64,
    pub shift: f64,
    pub lift: f64,
    /// Сигнал, на котором ветви сходятся.
    pub cut: f64,
    pub gain: f64,
    pub offset: f64,
    pub power: f64,
}

/// Ветвь теней в том виде, в каком её печатают производители.
#[derive(Clone, Copy)]
enum Shadows {
    /// Прямая `s = slope * x + black`.
    Line { slope: f64, black: f64 },
    /// Продолжение логарифма прямой линией ниже чёрного. Canon отражает там саму кривую, но в
    /// этих числах только шум матрицы, и разница меньше одной тысячной.
    Tangent,
    /// Степень: `s = gain * (x - zero) ^ power`.
    Power { gain: f64, zero: f64, power: f64 },
}

impl LogCurve {
    /// Кривая из документа производителя: `s = c * log10(a * x + b) + d`, выше сигнала `cut`.
    fn published([a, b, c, d]: [f64; 4], cut: f64, shadows: Shadows) -> Self {
        let rate = std::f64::consts::LN_10 / c;
        let log = Self {
            rate,
            shift: -d * rate - a.ln(),
            lift: b / a,
            cut,
            gain: 0.0,
            offset: 0.0,
            power: 1.0,
        };
        let (gain, offset, power) = match shadows {
            Shadows::Line { slope, black } => (1.0 / slope, -black / slope, 1.0),
            Shadows::Tangent => {
                let light = log.bright(cut);
                let slope = rate * (light + log.lift);
                (slope, light - slope * cut, 1.0)
            }
            Shadows::Power { gain, zero, power } => (1.0 / gain, zero, 1.0 / power),
        };
        Self {
            gain,
            offset,
            power,
            ..log
        }
    }

    /// Та же кривая, если её сигнал в документе умножен на `span` и сдвинут на `start`.
    fn stored_as(self, start: f64, span: f64) -> Self {
        Self {
            rate: self.rate / span,
            shift: self.shift - self.rate * start / span,
            cut: self.cut * span + start,
            gain: self.gain / span,
            offset: self.offset - self.gain * start / span,
            ..self
        }
    }

    /// Та же кривая, если весь её свет в `times` раз ярче.
    fn brighter(self, times: f64) -> Self {
        Self {
            shift: self.shift + times.ln(),
            lift: self.lift * times,
            gain: self.gain * times,
            offset: self.offset * times,
            ..self
        }
    }

    fn bright(&self, signal: f64) -> f64 {
        (self.rate * signal + self.shift).exp() - self.lift
    }

    /// Сигнал файла в свет.
    pub fn decode(&self, signal: f64) -> f64 {
        if signal > self.cut {
            return self.bright(signal);
        }
        let bent = self.gain * signal;
        // Прямая продолжается и ниже нуля, у степени там уже чёрный.
        let bent = if self.power == 1.0 {
            bent
        } else {
            bent.max(0.0).powf(self.power)
        };
        bent + self.offset
    }

    /// Свет в сигнал: обратно к [`Self::decode`]. Ниже чёрного степенной ветви — её нижний край.
    pub fn encode(&self, light: f64) -> f64 {
        if light > self.decode(self.cut) {
            return ((light + self.lift).ln() - self.shift) / self.rate;
        }
        let bent = light - self.offset;
        let bent = if self.power == 1.0 {
            bent
        } else {
            bent.max(0.0).powf(1.0 / self.power)
        };
        bent / self.gain
    }
}

/// Коды, из которых состоит сигнал обычного видео на 10 битах: чёрный и расстояние до белого.
pub(crate) const VIDEO_BLACK_CODE: f64 = 64.0;
pub(crate) const VIDEO_CODES: f64 = 876.0;
pub(crate) const TOP_CODE: f64 = 1023.0;

/// Доля белой поверхности в единице Canon и старых кривых Sony.
const WHITE_CARD: f64 = 0.9;

/// Sony, «S-Gamut3.Cine/S-Log3 Technical Summary».
pub fn s_log3() -> LogCurve {
    let span = 0.18 + 0.01;
    LogCurve::published(
        [1.0 / span, 0.01 / span, 261.5 / TOP_CODE, 420.0 / TOP_CODE],
        171.210_294_692_9 / TOP_CODE,
        Shadows::Line {
            slope: (171.210_294_692_9 - 95.0) / 0.01125 / TOP_CODE,
            black: 95.0 / TOP_CODE,
        },
    )
}

/// Sony, «S-Log2 Technical Paper»: кривая S-Log с запасом 219/155. В документе сигнал дан
/// в шкале видео, здесь — в кодах файла, как у остальных кривых Sony.
pub fn s_log2() -> LogCurve {
    LogCurve::published(
        [1.0, 0.037_584, 0.432_699, 0.616_596 + 0.03],
        0.030_001_222_851_889_303,
        Shadows::Line {
            slope: 5.0,
            black: 0.030_001_222_851_889_303,
        },
    )
    .stored_as(VIDEO_BLACK_CODE / TOP_CODE, VIDEO_CODES / TOP_CODE)
    .brighter(WHITE_CARD * 219.0 / 155.0)
}

/// Canon, «Canon Log Gamma Curves» 1.2.
pub fn canon_log() -> LogCurve {
    let black = 0.125_122_48;
    LogCurve::published([10.1596, 1.0, 0.453_101_79, black], black, Shadows::Tangent)
        .brighter(WHITE_CARD)
}

pub fn canon_log2() -> LogCurve {
    let black = 0.092_864_125;
    LogCurve::published(
        [87.099_375_46, 1.0, 0.241_360_77, black],
        black,
        Shadows::Tangent,
    )
    .brighter(WHITE_CARD)
}

pub fn canon_log3() -> LogCurve {
    LogCurve::published(
        [14.983_25, 1.0, 0.367_268_45, 0.122_405_37],
        0.152_778_91,
        Shadows::Line {
            slope: 1.975_479_8,
            black: 0.125_122_19,
        },
    )
    .brighter(WHITE_CARD)
}

/// Panasonic, «V-Log/V-Gamut Reference Manual».
pub fn v_log() -> LogCurve {
    LogCurve::published(
        [1.0, 0.008_73, 0.241_514, 0.598_206],
        0.181,
        Shadows::Line {
            slope: 5.6,
            black: 0.125,
        },
    )
}

/// Fujifilm, «F-Log Data Sheet».
pub fn f_log() -> LogCurve {
    LogCurve::published(
        [0.555_556, 0.009_468, 0.344_676, 0.790_453],
        0.100_537_775_223_865,
        Shadows::Line {
            slope: 8.735_631,
            black: 0.092_864,
        },
    )
}

/// Fujifilm, «F-Log2 Data Sheet».
pub fn f_log2() -> LogCurve {
    LogCurve::published(
        [5.555_556, 0.064_829, 0.245_281, 0.384_316],
        0.100_686_685_370_811,
        Shadows::Line {
            slope: 8.799_461,
            black: 0.092_864,
        },
    )
}

/// Nikon, «N-Log Specification Document». Логарифм там натуральный, в тенях — кубический корень.
pub fn n_log() -> LogCurve {
    LogCurve::published(
        [
            1.0,
            0.0,
            150.0 / TOP_CODE * std::f64::consts::LN_10,
            619.0 / TOP_CODE,
        ],
        452.0 / TOP_CODE,
        Shadows::Power {
            gain: 650.0 / TOP_CODE,
            zero: -0.0075,
            power: 1.0 / 3.0,
        },
    )
}

/// DJI, «White Paper on D-Log and D-Gamut». D-Log M — другая кривая, её DJI не публикует.
pub fn d_log() -> LogCurve {
    // Производитель печатает готовую обратную формулу: `10 ^ (3.89616 * s - 2.27752)`.
    LogCurve::published(
        [0.9892, 0.0108, 1.0 / 3.896_16, 2.277_52 / 3.896_16],
        0.14,
        Shadows::Line {
            slope: 6.025,
            black: 0.0929,
        },
    )
}

/// ARRI, «ALEXA Log C Curve», EI 800. Для других EI числа чуть иные, но EI в файл пишут редко.
pub fn log_c3() -> LogCurve {
    LogCurve::published(
        [5.555_556, 0.052_272, 0.247_190, 0.385_537],
        5.367_655 * 0.010_591 + 0.092_809,
        Shadows::Line {
            slope: 5.367_655,
            black: 0.092_809,
        },
    )
}

/// ARRI, «LogC4 Specification».
pub fn log_c4() -> LogCurve {
    let ln2 = std::f64::consts::LN_2;
    let a = (262_144.0 - 16.0) / 117.45;
    let span = (TOP_CODE - 95.0) / TOP_CODE;
    let black = 95.0 / TOP_CODE;
    // В документе логарифм двоичный: `(log2(a * x + 64) - 6) / 14 * span + black`.
    let c = span / 14.0 / std::f64::consts::LOG10_2;
    let slope = (7.0 * ln2 * (7.0 - 14.0 * black / span).exp2()) / (a * span);
    let zero = ((6.0 - 14.0 * black / span).exp2() - 64.0) / a;
    LogCurve::published(
        [a, 64.0, c, black - 6.0 * span / 14.0],
        0.0,
        Shadows::Line {
            slope: 1.0 / slope,
            black: -zero / slope,
        },
    )
}

/// RED, «White Paper on REDWideGamutRGB and Log3G10».
pub fn log3g10() -> LogCurve {
    LogCurve::published(
        [155.975_327, 0.01 * 155.975_327 + 1.0, 0.224_282, 0.0],
        0.0,
        Shadows::Line {
            slope: 15.1927,
            black: 0.01 * 15.1927,
        },
    )
}

/// Blackmagic, «Generation 5 Color Science».
pub fn film_generation5() -> LogCurve {
    LogCurve::published(
        [
            1.0,
            0.005_494_072_432_257_808,
            0.086_928_760_654_912_24 * std::f64::consts::LN_10,
            0.530_013_339_229_193_9,
        ],
        8.283_605_932_402_494 * 0.005 + 0.092_465_753_424_657_53,
        Shadows::Line {
            slope: 8.283_605_932_402_494,
            black: 0.092_465_753_424_657_53,
        },
    )
}

/// Blackmagic, «DaVinci Resolve Wide Gamut Intermediate».
pub fn davinci_intermediate() -> LogCurve {
    let c = 0.073_292_48;
    LogCurve::published(
        [1.0, 0.0075, c / std::f64::consts::LOG10_2, c * 7.0],
        0.027_406_68,
        Shadows::Line {
            slope: 10.444_268_55,
            black: 0.0,
        },
    )
}

/// Телефоны в тенях берут квадратный корень: `s = sigma * (x - zero) ^ 2`.
fn phone_log(sigma: f64, beta: f64, gamma: f64, delta: f64, zero: f64, joint: f64) -> LogCurve {
    LogCurve::published(
        [1.0, beta, gamma / std::f64::consts::LOG10_2, delta],
        sigma * (joint - zero).powi(2),
        Shadows::Power {
            gain: sigma,
            zero,
            power: 2.0,
        },
    )
}

/// Apple, «Apple Log Profile White Paper».
pub fn apple_log() -> LogCurve {
    phone_log(
        47.287_112_36,
        0.009_640_52,
        0.085_504_79,
        0.693_369_45,
        -0.056_410_88,
        0.01,
    )
}

/// Leica, «L-Log Reference Manual».
pub fn l_log() -> LogCurve {
    LogCurve::published(
        [1.3, 0.0115, 0.27, 0.6],
        0.138,
        Shadows::Line {
            slope: 8.0,
            black: 0.09,
        },
    )
}
