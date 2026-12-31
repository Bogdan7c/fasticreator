//! Лёгкие копии тяжёлых файлов: раздел `[proxies]` файла настроек.
use crate::preferences::described::described;
use crate::{
    engine::{
        ahead::proxies::{ProxyFiles, ProxyRules, ProxyWriting},
        format_trials::FormatTrials,
    },
    preferences::ProxyWish,
};
use media_engine::{
    films::{FilmCoder, FilmQuality, FilmRate, FilmRecipe},
    playback::Stills,
    proxies::ProxyScale,
};
use serde::{Deserialize, Serialize};
use std::{
    ops::RangeInclusive,
    path::{Path, PathBuf},
    time::Duration,
};

described! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct ProxySettings {
        /// Пользоваться ли копиями: выключено — плеер читает оригиналы, и новых копий не делают.
        #[setting(choice().on(SettingsPage::Proxies))]
        pub in_use: bool,
        /// Для каких файлов делать копии.
        #[setting(choice().on(SettingsPage::Proxies))]
        pub files: ProxyChoice,
        /// Какую долю времени кадра, в процентах, могут занять файлы, которые видны вместе. Выше неё
        /// самые тяжёлые из них получают копии. Остальное время нужно эффектам и сборке кадра.
        #[setting(choice().within(Self::HEAVY_PERCENTS).on(SettingsPage::Proxies))]
        pub heavy_percent: u32,
        /// Чем задан размер копии.
        #[setting(choice().on(SettingsPage::Proxies))]
        pub size: ProxySize,
        /// Во сколько раз сторона копии короче, чем у файла. Действует, когда размер задан долей.
        #[setting(choice().within(Self::DIVISORS).on(SettingsPage::Proxies))]
        pub divisor: u32,
        /// Короче этого, в точках, длинная сторона копии не бывает. Действует, когда размер задан долей.
        #[setting(choice().within(Self::LONG_SIDES).on(SettingsPage::Proxies))]
        pub least_side: u32,
        /// Длинная сторона копии в точках: 1280 — это 1280 × 720. Действует, когда задано разрешение.
        #[setting(choice().within(Self::LONG_SIDES).on(SettingsPage::Proxies))]
        pub long_side: u32,
        /// Рисовать ли кадр на паузе заново по оригиналам.
        #[setting(choice().on(SettingsPage::Proxies))]
        pub sharpen_stills: bool,
        /// Сколько миллисекунд кадр должен простоять, прежде чем его нарисуют заново по оригиналам.
        #[setting(choice().within(Self::SHARPEN_AFTER_MS).on(SettingsPage::Proxies))]
        pub sharpen_after_ms: u32,
        /// Чем писать. Без ключа формат видеокарты выбирает программа.
        #[setting(choice().on(SettingsPage::Proxies))]
        pub coder: Option<FilmCoder>,
        /// Чем задано, сколько места займёт копия.
        #[setting(choice().on(SettingsPage::Proxies))]
        pub measure: ProxyMeasure,
        /// Насколько точно хранить картинку копии.
        #[setting(choice().on(SettingsPage::Proxies))]
        pub quality: FilmQuality,
        /// Поток в мегабитах на секунду. Действует, когда место считают по нему.
        #[setting(choice().within(FilmRecipe::MEGABITS).on(SettingsPage::Proxies))]
        pub megabits: u32,
        /// Опорный кадр раз в столько кадров.
        #[setting(choice().within(FilmRecipe::KEYS).on(SettingsPage::Proxies))]
        pub key_every: u32,
        /// Ключи кодера FFmpeg. Среди них бывают имена файлов, которые кодер запишет сам.
        #[setting(owner_only(Why::WritesToDisk))]
        pub options: String,
        /// Файлы, которым копия нужна всегда.
        #[setting(place(PlaceUse::Reads))]
        pub always: Vec<PathBuf>,
        /// Файлы, которым копия не нужна никогда.
        #[setting(place(PlaceUse::Reads))]
        pub never: Vec<PathBuf>,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyChoice {
    /// Те, что компьютер разбирает с трудом.
    Smart,
    Everything,
    /// Только те, что названы в меню файла.
    ByHand,
}

/// Чем задан размер копии.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxySize {
    /// Долей исходника.
    Share,
    Resolution,
}

/// Чем задано, сколько места займёт копия.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProxyMeasure {
    Quality,
    BitRate,
}

impl ProxySettings {
    pub const HEAVY_PERCENTS: RangeInclusive<u32> = 5..=100;
    pub const DIVISORS: RangeInclusive<u32> = 1..=8;
    /// Мельче 640 × 360 на картинке уже ничего не разобрать.
    pub const LONG_SIDES: RangeInclusive<u32> = 640..=8192;
    pub const SHARPEN_AFTER_MS: RangeInclusive<u32> = 50..=5000;

    pub fn scale(&self) -> ProxyScale {
        match self.size {
            ProxySize::Share => ProxyScale::Share {
                divisor: within(self.divisor, &Self::DIVISORS),
                least_side: within(self.least_side, &Self::LONG_SIDES),
            },
            ProxySize::Resolution => {
                ProxyScale::LongSide(within(self.long_side, &Self::LONG_SIDES))
            }
        }
    }

    pub fn stills(&self) -> Stills {
        if !self.sharpen_stills {
            return Stills::AsPlayed;
        }
        let patience = within(self.sharpen_after_ms, &Self::SHARPEN_AFTER_MS);
        Stills::ExactAfter(Duration::from_millis(patience.into()))
    }

    /// Те же настройки языком движка: числа за краем уже прижаты.
    pub fn rules(&self) -> ProxyRules {
        ProxyRules {
            in_use: self.in_use,
            files: match self.files {
                ProxyChoice::Smart => ProxyFiles::Heavy,
                ProxyChoice::Everything => ProxyFiles::Everything,
                ProxyChoice::ByHand => ProxyFiles::Named,
            },
            footage_share: self.footage_share(),
            scale: self.scale(),
            writing: ProxyWriting {
                coder: self.coder.clone(),
                rate: match self.measure {
                    ProxyMeasure::Quality => FilmRate::Quality(self.quality),
                    ProxyMeasure::BitRate => {
                        FilmRate::Megabits(within(self.megabits, &FilmRecipe::MEGABITS))
                    }
                },
                key_every: within(self.key_every, &FilmRecipe::KEYS),
                options: self.options.clone(),
            },
            always: self.always.clone(),
            never: self.never.clone(),
        }
    }

    /// Какую долю времени кадра можно отдать файлам.
    pub fn footage_share(&self) -> f64 {
        f64::from(within(self.heavy_percent, &Self::HEAVY_PERCENTS)) / 100.0
    }

    /// Чем писать следующую копию.
    pub fn recipe(&self, trials: &FormatTrials) -> FilmRecipe {
        self.rules().writing.recipe(trials)
    }

    pub fn wish_of(&self, file: &Path) -> ProxyWish {
        let is_in = |list: &[PathBuf]| list.iter().any(|one| one == file);
        if is_in(&self.never) {
            ProxyWish::Never
        } else if is_in(&self.always) {
            ProxyWish::Always
        } else {
            ProxyWish::Automatic
        }
    }

    pub fn set_wish(&mut self, file: &Path, wish: ProxyWish) {
        self.always.retain(|one| one != file);
        self.never.retain(|one| one != file);
        match wish {
            ProxyWish::Automatic => {}
            ProxyWish::Always => self.always.push(file.to_owned()),
            ProxyWish::Never => self.never.push(file.to_owned()),
        }
    }
}

/// Число за краем из файла встаёт на край.
fn within(number: u32, limits: &RangeInclusive<u32>) -> u32 {
    number.clamp(*limits.start(), *limits.end())
}

impl Default for ProxySettings {
    fn default() -> Self {
        Self {
            in_use: true,
            files: ProxyChoice::Smart,
            heavy_percent: 50,
            size: ProxySize::Share,
            divisor: 2,
            least_side: 1280,
            long_side: 1280,
            sharpen_stills: true,
            sharpen_after_ms: 350,
            coder: None,
            measure: ProxyMeasure::Quality,
            quality: FilmQuality::Balanced,
            megabits: 60,
            key_every: 1,
            options: String::new(),
            always: Vec::new(),
            never: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{engine::format_trials::Verdict, test_support::TempDir};
    use media_engine::films::FilmFormat;

    #[test]
    fn the_file_is_read_and_silly_numbers_are_corrected() {
        let read = |text: &str| toml::from_str::<ProxySettings>(text);
        assert_eq!(read("").unwrap(), ProxySettings::default());
        let text = r#"
            divisor = 0
            least_side = 1
            sharpen_after_ms = 0
            coder = { processor = "dnxhd" }
            options = "profile=dnxhr_lb"
            always = ["/clips/a.mov"]
        "#;
        let settings = read(text).unwrap();
        assert_eq!(settings.coder, Some(FilmCoder::Processor("dnxhd".into())));
        let least = ProxyScale::Share {
            divisor: 1,
            least_side: 640,
        };
        assert_eq!(settings.scale(), least);
        let named = read("size = \"resolution\"\nlong_side = 640").unwrap();
        assert_eq!(named.scale(), ProxyScale::LongSide(640));
        let tiny = read("size = \"resolution\"\nlong_side = 2").unwrap();
        assert_eq!(tiny.scale(), ProxyScale::LongSide(640));
        assert_eq!(
            settings.stills(),
            Stills::ExactAfter(Duration::from_millis(50))
        );
        let written = toml::to_string(&settings).unwrap();
        assert_eq!(read(&written).unwrap(), settings);
        let card = ProxySettings {
            coder: Some(FilmCoder::Card(FilmFormat::Av1)),
            ..ProxySettings::default()
        };
        assert_eq!(read(&toml::to_string(&card).unwrap()).unwrap(), card);
        assert!(read("coder = { card = \"betamax\" }").is_err());
    }

    #[test]
    fn every_choice_reaches_the_recipe() {
        let home = TempDir::new("proxy-recipe");
        let trials = FormatTrials::within(home.path().to_owned(), "card");
        let usual = ProxySettings::default();
        assert_eq!(usual.recipe(&trials), FilmRecipe::default());
        trials.remember(FilmFormat::Hevc, Verdict::Fails);
        let coder = FilmCoder::Card(FilmFormat::Av1);
        assert_eq!(usual.recipe(&trials).coder, coder, "Auto обходит негодное");
        let own = ProxySettings {
            coder: Some(FilmCoder::Processor("libx264".into())),
            measure: ProxyMeasure::BitRate,
            megabits: 1_000_000,
            key_every: 12,
            options: "preset=veryfast".into(),
            ..usual
        };
        let recipe = own.recipe(&trials);
        assert_eq!(recipe.rate, FilmRate::Megabits(4000));
        assert_eq!(
            (recipe.key_every, recipe.options.as_str()),
            (12, "preset=veryfast")
        );
    }

    #[test]
    fn a_wish_replaces_the_previous_one() {
        let mut settings = ProxySettings::default();
        let file = Path::new("/clips/a.mov");
        for wish in [ProxyWish::Always, ProxyWish::Never, ProxyWish::Automatic] {
            settings.set_wish(file, wish);
            assert_eq!(settings.wish_of(file), wish);
        }
        assert!(settings.always.is_empty() && settings.never.is_empty());
    }
}
