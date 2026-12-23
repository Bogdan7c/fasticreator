//! Какой Log ждёт таблица. В самих файлах этого не пишут, зато производители называют их по
//! одному правилу: «откуда — куда», например `ARRI_LogC3-to-Gamma24_Rec709`.
use crate::Profile;

/// Log, названный в имени таблицы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogInName {
    Known(Profile),
    /// Имя обещает Log, но без открытой формулы или без указания какой.
    Unnamed,
}

/// Приметы по порядку: длинное имя стоит раньше короткого, которое в нём прячется.
const SIGNS: [(&str, LogInName); 36] = {
    use LogInName::{Known, Unnamed};
    [
        ("sgamut3slog3", Known(Profile::SLog3)),
        ("slog3sgamut3cine", Known(Profile::SLog3Cine)),
        ("slog3sgamut3", Known(Profile::SLog3)),
        ("slog3", Known(Profile::SLog3Cine)),
        ("slog2", Known(Profile::SLog2)),
        ("bt2020canonlog3", Known(Profile::CLog3Bt2020)),
        ("bt2020clog3", Known(Profile::CLog3Bt2020)),
        ("canonlog3", Known(Profile::CLog3)),
        ("canonlog2", Known(Profile::CLog2)),
        ("canonlog", Known(Profile::CLog)),
        ("clog3", Known(Profile::CLog3)),
        ("clog2", Known(Profile::CLog2)),
        ("clog", Known(Profile::CLog)),
        ("flog2c", Known(Profile::FLog2C)),
        ("flog2", Known(Profile::FLog2)),
        ("flog", Known(Profile::FLog)),
        ("nlog", Known(Profile::NLog)),
        // Формулу D-Log M компания DJI не публикует.
        ("dlogm", Unnamed),
        ("dlog", Known(Profile::DLog)),
        ("logc4", Known(Profile::LogC4)),
        ("logc3", Known(Profile::LogC3)),
        ("logc", Known(Profile::LogC3)),
        ("log3g10", Known(Profile::Log3G10)),
        ("filmgen5", Known(Profile::FilmGen5)),
        ("gen5film", Known(Profile::FilmGen5)),
        ("davinciintermediate", Known(Profile::DavinciIntermediate)),
        ("dwgintermediate", Known(Profile::DavinciIntermediate)),
        ("dwgdi", Known(Profile::DavinciIntermediate)),
        ("applelog2", Unnamed),
        ("applelog", Known(Profile::AppleLog)),
        ("llog", Known(Profile::LLog)),
        ("logto", Unnamed),
        ("log2rec", Unnamed),
        ("log709", Unnamed),
        ("log2709", Unnamed),
        ("fromlog", Unnamed),
    ]
};

/// Ищет Log среди того, что таблица принимает. Log после «to» — это то, что она отдаёт.
pub(super) fn log_in(name: &str) -> Option<LogInName> {
    // «Vlog» — жанр съёмки, а кривая Panasonic пишется с двумя заглавными или через черту.
    let is_panasonic = ["VLog", "V-Log", "V_Log", "V Log", "VLOG", "V-LOG", "v-log"];
    if is_panasonic.iter().any(|sign| name.contains(sign)) {
        return Some(LogInName::Known(Profile::VLog));
    }
    let letters = name.chars().filter(|letter| letter.is_alphanumeric());
    let letters: String = letters.flat_map(char::to_lowercase).collect();
    let taken = |sign: &str| {
        let mut places = letters.match_indices(sign);
        places.any(|(place, _)| !letters[..place].ends_with("to"))
    };
    let mut signs = SIGNS.into_iter();
    signs.find(|(sign, _)| taken(sign)).map(|(_, log)| log)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Имена настоящих таблиц производителей и того, что люди кладут рядом с ними.
    #[test]
    fn logs_are_found_in_real_names() {
        use LogInName::{Known, Unnamed};
        for (name, expected) in [
            (
                "ARRI_LogC3-to-Gamma24_Rec709_D65-v1_33",
                Some(Known(Profile::LogC3)),
            ),
            (
                "ARRI_LogC4-to-Gamma24_Rec709-D65_v1_65",
                Some(Known(Profile::LogC4)),
            ),
            (
                "XH2S_FLog_FGamut_to_ETERNA_BT.709_33grid_V.1.00",
                Some(Known(Profile::FLog)),
            ),
            (
                "XH2S_FLog2_FGamut_to_WDR_BT.709_33grid_V.1.00",
                Some(Known(Profile::FLog2)),
            ),
            (
                "XH2S_FLog2C_FGamutC_to_ETERNA_BT.709_33grid_V.1.00",
                Some(Known(Profile::FLog2C)),
            ),
            ("VLog_to_V709_forV35_ver100", Some(Known(Profile::VLog))),
            ("D-Log to Rec709", Some(Known(Profile::DLog))),
            ("DJI_OSMO_Action_5_Pro_D-Log_M_to_Rec709_V1", Some(Unnamed)),
            (
                "1_SGamut3CineSLog3_To_LC-709",
                Some(Known(Profile::SLog3Cine)),
            ),
            ("SLog3SGamut3.CineToLC-709", Some(Known(Profile::SLog3Cine))),
            (
                "CinemaGamut_CanonLog2-to-BT709_WideDR_33_FF",
                Some(Known(Profile::CLog2)),
            ),
            (
                "N-Log_BT2020_to_REC709_BT1886_size_33",
                Some(Known(Profile::NLog)),
            ),
            ("AppleLogToRec709-v1.0", Some(Known(Profile::AppleLog))),
            ("Rec709_to_LogC3", None),
            ("WVO-to-LogC4_v1_3D_33", None),
            ("Warm travel vlog 01", None),
            ("Kodak 2383 D65", None),
            ("Teal & Orange", None),
            ("", None),
        ] {
            assert_eq!(log_in(name), expected, "{name}");
        }
    }
}
