//! Когда прозвучало каждое слово уже известного текста.
//!
//! Сеть omniASR CTC 300M (Meta, Apache-2.0) каждые 20 мс говорит, какая буква звучит. Дальше
//! буквы текста раскладываются по этим оценкам так, чтобы вместе было вероятнее всего.
//!
//! | Часть | Чем занята |
//! |---|---|
//! | `model` | Строение сети и её веса |
//! | `run` | Записать прогон сети для видеокарты |
//! | `letters` | Текст → слова и буквы, которые знает сеть |
//! | `path` | Буквы и оценки → место каждого слова |
//! | `hum` | Голос между словами, которого нет в тексте: «эээ» |
//! | `keeper` | Кусок звука с текстом от начала до конца |
mod hum;
mod keeper;
mod letters;
mod model;
mod path;
mod run;

pub(crate) use keeper::Timekeeper;
pub use model::TimingModel;

use crate::speech::WINDOW_SAMPLES;
use std::ops::Range;

/// Файлы модели в её папке, под именами с Hugging Face: веса и буквы.
pub const FILES: [&str; 2] = ["model.safetensors", "vocab.json"];
/// Отсчётов в одном ряду оценок: 20 мс.
const HOP: u32 = 320;
/// Рядов в одном прогоне.
const ROWS: u32 = WINDOW_SAMPLES / HOP;

/// Слово фразы и его место от начала куска.
#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub seconds: Range<f32>,
    /// Какие байты текста фразы оно занимает, вместе со знаками препинания.
    pub text: Range<usize>,
}

/// Что нашлось в куске звука.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Found {
    /// Слова каждой фразы.
    pub(crate) phrases: Vec<Vec<Word>>,
    /// Запинки между словами по порядку, секунды от начала куска.
    pub(crate) hums: Vec<Range<f32>>,
}

#[cfg(test)]
pub(crate) mod tests;
