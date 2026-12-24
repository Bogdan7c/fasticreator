//! Чем писать лёгкие копии: формат, точность, опорные кадры и ключи кодера — всё на выбор.
//!
//! Восемь форматов пишет и читает видеокарта, это [`FilmFormat`]. Остальное — любой видеокодер
//! установленного FFmpeg по его имени: такой считает процессор, и выбирает его только владелец.
use super::format::{FilmFormat, FilmQuality, FilmStyle};
use crate::{
    export::{
        Container,
        video::{Bits, KeyFrames, VideoPlan},
    },
    time::FrameRate,
    timeline::PixelSize,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::RangeInclusive};

/// Кто сжимает кадры.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilmCoder {
    Card(FilmFormat),
    /// Имя видеокодера FFmpeg.
    Processor(String),
}

/// Сколько места отдать картинке.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilmRate {
    /// Одинаковая точность каждого кадра.
    Quality(FilmQuality),
    /// Средний поток, в мегабитах на секунду исходника.
    Megabits(u32),
}

/// Полное описание записи.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilmRecipe {
    pub coder: FilmCoder,
    pub rate: FilmRate,
    /// Опорный кадр раз в столько кадров. Единица — прыжок в любое место мгновенный.
    pub key_every: u32,
    /// Ключи кодера, как их пишут в FFmpeg: `profile=dnxhr_hq:threads=8`. `pix_fmt` тоже здесь.
    pub options: String,
}

impl FilmRecipe {
    pub const KEYS: RangeInclusive<u32> = 1..=300;
    pub const MEGABITS: RangeInclusive<u32> = 1..=4000;

    /// Кодер видеокарты с обычной точностью.
    pub fn on_card(format: FilmFormat) -> Self {
        Self::from(FilmStyle {
            format,
            quality: FilmQuality::default(),
        })
    }

    /// Ключи по одному. Лишние пробелы не мешают, а ключ без значения — ошибка.
    pub(super) fn parsed_options(&self) -> Result<BTreeMap<String, String>, String> {
        let parts = self.options.split([':', ' ', '\n']).map(str::trim);
        parts
            .filter(|part| !part.is_empty())
            .map(|part| {
                let (name, value) = part
                    .split_once('=')
                    .filter(|(name, value)| !name.is_empty() && !value.is_empty())
                    .ok_or_else(|| format!("option {part} has no value"))?;
                Ok((name.trim_start_matches('-').to_owned(), value.to_owned()))
            })
            .collect()
    }

    /// Поток в битах на секунду ролика. Кадры в нём лежат через равное время, поэтому поток исходника
    /// пересчитывается на число кадров.
    pub(super) fn stream(&self, source_rate: f64, film_rate: FrameRate) -> Option<u64> {
        let FilmRate::Megabits(megabits) = self.rate else {
            return None;
        };
        let megabits = megabits.clamp(*Self::MEGABITS.start(), *Self::MEGABITS.end());
        let film_rate = f64::from(film_rate.numerator) / f64::from(film_rate.denominator.max(1));
        let share = film_rate / source_rate.max(1.0);
        Some((f64::from(megabits) * 1e6 * share) as u64)
    }

    pub(super) fn keys(&self) -> u32 {
        self.key_every.clamp(*Self::KEYS.start(), *Self::KEYS.end())
    }

    /// План для кодера видеокарты.
    pub(super) fn card_plan(
        &self,
        format: FilmFormat,
        size: PixelSize,
        source_rate: f64,
        film_rate: FrameRate,
    ) -> VideoPlan {
        let quality = match self.rate {
            FilmRate::Quality(quality) => quality,
            FilmRate::Megabits(_) => FilmQuality::default(),
        };
        let mut plan = FilmStyle { format, quality }.plan(size, film_rate);
        // У ProRes и APV свой счёт битам, и каждый кадр у них опорный.
        if format.takes_bit_rate() {
            if let Some(stream) = self.stream(source_rate, film_rate) {
                plan.bits = Bits::Stream(stream);
            }
            plan.key_frames = match self.keys() {
                1 => KeyFrames::Each,
                every => KeyFrames::EveryFrames(every),
            };
        }
        plan
    }
}

impl From<FilmStyle> for FilmRecipe {
    fn from(style: FilmStyle) -> Self {
        Self {
            coder: FilmCoder::Card(style.format),
            rate: FilmRate::Quality(style.quality),
            key_every: match style.format {
                FilmFormat::HevcSparse => 15,
                _ => 1,
            },
            options: String::new(),
        }
    }
}

impl Default for FilmRecipe {
    fn default() -> Self {
        FilmStyle::default().into()
    }
}

/// Контейнеры, в которых номера кадров находятся точно, по порядку предпочтения.
pub(super) const CONTAINERS: [Container; 3] = [Container::Mov, Container::Mp4, Container::Mkv];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_are_read_the_way_ffmpeg_writes_them() {
        let with = |options: &str| FilmRecipe {
            options: options.to_owned(),
            ..FilmRecipe::default()
        };
        let known = with("profile=dnxhr_hq: threads=8 -preset=fast").parsed_options();
        let known: Vec<_> = known.unwrap().into_iter().collect();
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        assert_eq!(
            known,
            [
                pair("preset", "fast"),
                pair("profile", "dnxhr_hq"),
                pair("threads", "8")
            ]
        );
        assert!(with("profile").parsed_options().is_err());
        assert!(with("=5").parsed_options().is_err());
        assert_eq!(with("").parsed_options(), Ok(BTreeMap::new()));
    }

    #[test]
    fn the_stream_is_counted_for_the_real_frame_rate() {
        let recipe = FilmRecipe {
            rate: FilmRate::Megabits(60),
            ..FilmRecipe::default()
        };
        let film = FrameRate {
            numerator: 30,
            denominator: 1,
        };
        assert_eq!(recipe.stream(60.0, film), Some(30_000_000));
        assert_eq!(recipe.stream(24.0, film), Some(75_000_000));
        assert_eq!(FilmRecipe::default().stream(24.0, film), None);
        let size = PixelSize {
            width: 64,
            height: 64,
        };
        let plan = |format| recipe.card_plan(format, size, 30.0, film);
        assert_eq!(plan(FilmFormat::Hevc).bits, Bits::Stream(60_000_000));
        assert_eq!(plan(FilmFormat::ProRes).bits, Bits::ByCodec);
    }

    #[test]
    fn a_recipe_outlives_the_file_it_is_written_to() {
        let recipe = FilmRecipe {
            coder: FilmCoder::Processor("dnxhd".into()),
            rate: FilmRate::Megabits(120),
            key_every: 1,
            options: "profile=dnxhr_hq".into(),
        };
        let text = serde_json::to_string(&recipe).unwrap();
        assert_eq!(serde_json::from_str::<FilmRecipe>(&text).unwrap(), recipe);
    }
}
