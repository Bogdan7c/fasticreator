//! Как понимать числа съёмки: кривая, охват и то, как они лежат в файле.
use crate::{
    BT709, BT2020, LogCurve, Primaries, Tone,
    log::{self, TOP_CODE, VIDEO_BLACK_CODE, VIDEO_CODES},
    primaries::camera,
};

/// Как число связано со светом.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Curve {
    /// Обычное видео: сигнал уже готов для экрана.
    Screen,
    Pq,
    Hlg,
    Log(LogCurve),
}

/// От чего производитель отсчитывает сигнал своей кривой.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Levels {
    /// От чёрного до белого, как в любом видео.
    Signal,
    /// Это сам код файла, делённый на 1023: чёрный — 95, а не ноль. Так пишут Sony, Canon,
    /// Panasonic, Fujifilm, Nikon и DJI. Спутать нельзя: тени уедут на целые ступени.
    Codes,
}

impl Levels {
    /// Множитель и сдвиг, которыми сигнал видео становится сигналом кривой. `full_range` —
    /// файл занимает все коды, и сигнал в нём уже отсчитан от них.
    pub const fn from_signal(self, full_range: bool) -> (f64, f64) {
        match self {
            Self::Codes if !full_range => (VIDEO_CODES / TOP_CODE, VIDEO_BLACK_CODE / TOP_CODE),
            Self::Codes | Self::Signal => (1.0, 0.0),
        }
    }
}

/// Полное описание записи.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Recording {
    pub curve: Curve,
    pub primaries: Primaries,
    pub levels: Levels,
}

impl Recording {
    /// Как её свет показывают на экране.
    pub fn tone(&self) -> Tone {
        match self.curve {
            Curve::Screen => Tone::SCREEN,
            Curve::Pq | Curve::Hlg => Tone::HDR,
            Curve::Log(curve) => Tone::camera(curve.decode(1.0)),
        }
    }
}

/// Профиль, который называют вручную или находят в файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Profile {
    Rec709,
    Pq,
    Hlg,
    SLog3Cine,
    SLog3,
    SLog2,
    CLog,
    CLog2,
    CLog3,
    CLog3Bt2020,
    VLog,
    FLog,
    FLog2,
    FLog2C,
    NLog,
    DLog,
    LogC3,
    LogC4,
    Log3G10,
    FilmGen5,
    DavinciIntermediate,
    AppleLog,
    LLog,
}

essence::essence! {
    enum Profile {
        Rec709, Pq, Hlg, SLog3Cine, SLog3, SLog2, CLog, CLog2, CLog3, CLog3Bt2020, VLog, FLog,
        FLog2, FLog2C, NLog, DLog, LogC3, LogC4, Log3G10, FilmGen5, DavinciIntermediate, AppleLog,
        LLog,
    }
}

impl Profile {
    /// Порядок — как в списке выбора: сначала готовое видео, затем съёмка.
    pub const ALL: [Self; 23] = [
        Self::Rec709,
        Self::Pq,
        Self::Hlg,
        Self::SLog3Cine,
        Self::SLog3,
        Self::SLog2,
        Self::CLog,
        Self::CLog2,
        Self::CLog3,
        Self::CLog3Bt2020,
        Self::VLog,
        Self::FLog,
        Self::FLog2,
        Self::FLog2C,
        Self::NLog,
        Self::DLog,
        Self::LogC3,
        Self::LogC4,
        Self::Log3G10,
        Self::FilmGen5,
        Self::DavinciIntermediate,
        Self::AppleLog,
        Self::LLog,
    ];

    /// Имя в файле проекта. Менять нельзя: проект перестанет узнавать профиль.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Rec709 => "rec709",
            Self::Pq => "pq",
            Self::Hlg => "hlg",
            Self::SLog3Cine => "s_log3_cine",
            Self::SLog3 => "s_log3",
            Self::SLog2 => "s_log2",
            Self::CLog => "c_log",
            Self::CLog2 => "c_log2",
            Self::CLog3 => "c_log3",
            Self::CLog3Bt2020 => "c_log3_bt2020",
            Self::VLog => "v_log",
            Self::FLog => "f_log",
            Self::FLog2 => "f_log2",
            Self::FLog2C => "f_log2c",
            Self::NLog => "n_log",
            Self::DLog => "d_log",
            Self::LogC3 => "log_c3",
            Self::LogC4 => "log_c4",
            Self::Log3G10 => "log3g10",
            Self::FilmGen5 => "film_gen5",
            Self::DavinciIntermediate => "davinci_intermediate",
            Self::AppleLog => "apple_log",
            Self::LLog => "l_log",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|profile| profile.key() == key)
    }

    /// Название, под которым профиль стоит в меню самой камеры.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Rec709 => "Rec.709",
            Self::Pq => "HDR PQ",
            Self::Hlg => "HDR HLG",
            Self::SLog3Cine => "S-Log3 / S-Gamut3.Cine",
            Self::SLog3 => "S-Log3 / S-Gamut3",
            Self::SLog2 => "S-Log2 / S-Gamut",
            Self::CLog => "C-Log / Cinema Gamut",
            Self::CLog2 => "C-Log2 / Cinema Gamut",
            Self::CLog3 => "C-Log3 / Cinema Gamut",
            Self::CLog3Bt2020 => "C-Log3 / BT.2020",
            Self::VLog => "V-Log / V-Gamut",
            Self::FLog => "F-Log",
            Self::FLog2 => "F-Log2",
            Self::FLog2C => "F-Log2 C",
            Self::NLog => "N-Log",
            Self::DLog => "D-Log / D-Gamut",
            Self::LogC3 => "LogC3",
            Self::LogC4 => "LogC4",
            Self::Log3G10 => "Log3G10",
            Self::FilmGen5 => "Film Gen 5",
            Self::DavinciIntermediate => "DaVinci Intermediate",
            Self::AppleLog => "Apple Log",
            Self::LLog => "L-Log",
        }
    }

    /// Съёмка в Log: без проявки она серая, и ей не нужен второй раз проявляющий LUT.
    pub const fn is_log(self) -> bool {
        !matches!(self, Self::Rec709 | Self::Pq | Self::Hlg)
    }

    pub fn recording(self) -> Recording {
        use Levels::{Codes, Signal};
        let log = |curve, primaries, levels| (Curve::Log(curve), primaries, levels);
        let (curve, primaries, levels) = match self {
            Self::Rec709 => (Curve::Screen, BT709, Signal),
            Self::Pq => (Curve::Pq, BT2020, Signal),
            Self::Hlg => (Curve::Hlg, BT2020, Signal),
            Self::SLog3Cine => log(log::s_log3(), camera::S_GAMUT3_CINE, Codes),
            Self::SLog3 => log(log::s_log3(), camera::S_GAMUT3, Codes),
            Self::SLog2 => log(log::s_log2(), camera::S_GAMUT3, Codes),
            Self::CLog => log(log::canon_log(), camera::CINEMA_GAMUT, Codes),
            Self::CLog2 => log(log::canon_log2(), camera::CINEMA_GAMUT, Codes),
            Self::CLog3 => log(log::canon_log3(), camera::CINEMA_GAMUT, Codes),
            Self::CLog3Bt2020 => log(log::canon_log3(), BT2020, Codes),
            Self::VLog => log(log::v_log(), camera::V_GAMUT, Codes),
            Self::FLog => log(log::f_log(), BT2020, Codes),
            Self::FLog2 => log(log::f_log2(), BT2020, Codes),
            Self::FLog2C => log(log::f_log2(), camera::F_GAMUT_C, Codes),
            Self::NLog => log(log::n_log(), BT2020, Codes),
            Self::DLog => log(log::d_log(), camera::D_GAMUT, Codes),
            Self::LogC3 => log(log::log_c3(), camera::WIDE_GAMUT3, Signal),
            Self::LogC4 => log(log::log_c4(), camera::WIDE_GAMUT4, Signal),
            Self::Log3G10 => log(log::log3g10(), camera::RED_WIDE_GAMUT, Signal),
            Self::FilmGen5 => log(log::film_generation5(), camera::FILM_GAMUT5, Signal),
            Self::DavinciIntermediate => {
                log(log::davinci_intermediate(), camera::DAVINCI_GAMUT, Signal)
            }
            Self::AppleLog => log(log::apple_log(), BT2020, Signal),
            Self::LLog => log(log::l_log(), BT2020, Codes),
        };
        Recording {
            curve,
            primaries,
            levels,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{WORKING, conversion};

    fn curve(profile: Profile) -> LogCurve {
        match profile.recording().curve {
            Curve::Log(curve) => curve,
            other => panic!("{profile:?}: {other:?}"),
        }
    }

    /// Свет для сигналов 0,1; 0,2; 0,4; 0,6; 0,8; 1,0 и сигнал серой карты. Числа посчитаны
    /// независимой библиотекой colour-science 0.4.7, а не этим кодом.
    #[test]
    fn curves_match_an_independent_library() {
        #[rustfmt::skip]
        let expected = [
            (Profile::SLog3, 0.410557, [0.00107761, 0.01851309, 0.1627641, 1.036797, 6.332665, 38.42093]),
            (Profile::SLog2, 0.339533, [0.003619929, 0.04791735, 0.2838991, 1.101718, 3.935951, 13.75827]),
            (Profile::CLog, 0.34339, [-0.0120633, 0.0410187, 0.2695294, 0.9009351, 2.645594, 7.466318]),
            (Profile::CLog2, 0.398255, [0.0007279309, 0.01838207, 0.1831956, 1.293976, 8.780204, 59.2345]),
            (Profile::CLog3, 0.343389, [-0.01144531, 0.03763672, 0.2822844, 1.139524, 4.143266, 14.6683]),
            (Profile::VLog, 0.423311, [-0.004464286, 0.01371964, 0.1423889, 1.008521, 6.838856, 46.08553]),
            (Profile::FLog, 0.459318, [0.0008168843, 0.01780782, 0.1155323, 0.4872885, 1.901497, 7.281325]),
            (Profile::FLog2, 0.391007, [0.0008109588, 0.02023324, 0.1968833, 1.351679, 8.900801, 58.25087]),
            (Profile::NLog, 0.363668, [-0.003601596, 0.02368723, 0.2419978, 0.9659273, 3.778524, 14.78086]),
            (Profile::DLog, 0.398765, [0.001178423, 0.02117639, 0.1821277, 1.150242, 6.973398, 41.99939]),
            (Profile::LogC3, 0.391007, [0.001339691, 0.02255701, 0.1965507, 1.317608, 8.540678, 55.07958]),
            (Profile::LogC4, 0.278396, [0.002274728, 0.06153444, 0.7376749, 6.481584, 55.2769, 469.8]),
            (Profile::Log3G10, 0.333333, [0.001487012, 0.03355519, 0.3730041, 3.018511, 23.63637, 184.3223]),
            (Profile::FilmGen5, 0.383562, [0.0009095371, 0.01695816, 0.2186131, 2.231434, 22.32243, 222.8609]),
            (Profile::DavinciIntermediate, 0.336043, [0.01261473, 0.04428912, 0.3358105, 2.268308, 15.07885, 100.0]),
            (Profile::AppleLog, 0.488272, [-0.01042457, 0.008623589, 0.08307602, 0.4594768, 2.36395, 12.0]),
            (Profile::LLog, 0.435314, [0.00125, 0.01653873, 0.1308923, 0.7603846, 4.225608, 23.30093]),
        ];
        for (profile, gray, lights) in expected {
            let curve = curve(profile);
            // Ниже чёрного у Canon прямая вместо отражённой кривой: там только шум.
            let tolerance = |light: f64| {
                if light < 0.0 {
                    2e-3
                } else {
                    light * 1e-4 + 1e-6
                }
            };
            for (signal, light) in [0.1, 0.2, 0.4, 0.6, 0.8, 1.0].into_iter().zip(lights) {
                let actual = curve.decode(signal);
                assert!(
                    (actual - light).abs() < tolerance(light),
                    "{profile:?} {signal}: {actual} вместо {light}"
                );
            }
            let actual = curve.decode(gray);
            assert!((actual - 0.18).abs() < 2e-4, "{profile:?}: {actual}");
        }
        let checked = expected.map(|(profile, ..)| curve(profile));
        for profile in Profile::ALL.into_iter().filter(|profile| profile.is_log()) {
            assert!(checked.contains(&curve(profile)), "{profile:?} не сверен");
        }
    }

    /// Упаковать свет обратно в Log — получить тот же сигнал: на этом держатся таблицы,
    /// которые проявляют сами.
    #[test]
    fn light_packs_back_into_the_same_signal() {
        for profile in Profile::ALL.into_iter().filter(|profile| profile.is_log()) {
            let curve = curve(profile);
            // Ниже чёрного у степенной ветви сигнала нет.
            for step in 0..=90 {
                let signal = 0.1 + f64::from(step) / 100.0;
                let back = curve.encode(curve.decode(signal));
                assert!(
                    (back - signal).abs() < 1e-3,
                    "{profile:?}: {back} вместо {signal}"
                );
            }
        }
    }

    /// Красный камеры в красках экрана; числа той же библиотеки.
    #[test]
    fn gamuts_match_an_independent_library() {
        #[rustfmt::skip]
        let expected = [
            (Profile::SLog3Cine, [1.62695, -0.17852, -0.04444]),
            (Profile::SLog3, [1.87792, -0.17681, -0.0262]),
            (Profile::CLog2, [1.92386, -0.20431, -0.02369]),
            (Profile::VLog, [1.80657, -0.17009, -0.02521]),
            (Profile::FLog2C, [2.11985, -0.23034, -0.01423]),
            (Profile::DLog, [1.67484, -0.09813, -0.04101]),
            (Profile::LogC3, [1.61752, -0.07057, -0.0211]),
            (Profile::LogC4, [1.89312, -0.2057, -0.01271]),
            (Profile::Log3G10, [1.98198, -0.17814, -0.1018]),
            (Profile::FilmGen5, [1.56842, -0.08636, -0.05204]),
            (Profile::DavinciIntermediate, [1.89861, -0.16895, -0.12154]),
        ];
        for (profile, red) in expected {
            let to_screen = conversion(profile.recording().primaries, WORKING);
            for (actual, expected) in to_screen.apply([1.0, 0.0, 0.0]).into_iter().zip(red) {
                assert!((actual - expected).abs() < 1e-3, "{profile:?}: {actual}");
            }
        }
    }

    /// Свет растёт вместе с сигналом, а на стыке ветвей нет ступеньки.
    #[test]
    fn curves_have_no_steps() {
        for profile in Profile::ALL.into_iter().filter(|profile| profile.is_log()) {
            let curve = curve(profile);
            let gap = curve.decode(curve.cut + 1e-9) - curve.decode(curve.cut);
            assert!(gap.abs() < 1e-3, "{profile:?}: {gap}");
            let lights = (0..=1000).map(|step| curve.decode(f64::from(step) / 1000.0));
            assert!(lights.is_sorted(), "{profile:?}");
            assert!(profile.recording().tone().peak() > 5.0, "{profile:?}");
        }
    }

    #[test]
    fn names_are_unique_and_readable_back() {
        for profile in Profile::ALL {
            assert_eq!(Profile::from_key(profile.key()), Some(profile));
            let same = |other: &Profile| other.label() == profile.label();
            assert_eq!(Profile::ALL.iter().filter(|other| same(other)).count(), 1);
        }
        assert_eq!(Profile::from_key("unknown"), None);
    }

    /// Серая карта S-Log3 — код 420 и в обычном, и в полном диапазоне файла.
    #[test]
    fn codes_mean_the_same_in_both_ranges() {
        let limited = (420.0 - 64.0) / 876.0;
        let full = 420.0 / 1023.0;
        for (signal, full_range) in [(limited, false), (full, true)] {
            let (gain, shift) = Levels::Codes.from_signal(full_range);
            let light = curve(Profile::SLog3).decode(signal * gain + shift);
            assert!((light - 0.18).abs() < 1e-9, "{light}");
        }
    }
}
