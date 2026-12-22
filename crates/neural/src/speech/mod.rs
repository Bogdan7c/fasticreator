//! Распознавание речи: Whisper (OpenAI, MIT) на собственных шейдерах.
//!
//! | Часть | Чем занята |
//! |---|---|
//! | `spectrum` | Звук → то, что слышит ухо |
//! | `model` | Строение сети и её веса |
//! | `run` | Записать прогон сети для видеокарты |
//! | `vocabulary` | Номера слогов → буквы |
//! | `rules` | Какой слог написать следующим |
//! | `line` | Текст одного куска: попытки и проверка на бред |
//! | `cut` | Порезать запись на куски по тихим местам |
//! | `job` | Задание для очереди: несколько кусков сразу |
mod cut;
mod job;
mod line;
mod model;
mod rules;
mod run;
mod spectrum;
mod vocabulary;

pub use cut::{cut, quiet_place};
pub use job::{Ask, Dictation, Piece, SpeechFolders, Transcribe};
pub use line::{Heard, Phrase};
pub use model::SpeechModel;

/// С какой частотой отсчётов сеть слушает звук.
pub const RATE: u32 = 16_000;
/// Сколько отсчётов сеть слушает за раз: 30 секунд.
pub const WINDOW_SAMPLES: u32 = 30 * RATE;
/// Файлы модели в её папке, под именами с Hugging Face: веса, словарь, правила.
pub const FILES: [&str; 3] = [
    "model.safetensors",
    "tokenizer.json",
    "generation_config.json",
];
/// Рядов у кодировщика: один на 20 мс.
const ROWS: u32 = 1500;
/// Отсчётов между соседними окнами спектра.
const HOP: u32 = 160;
/// Отсчётов между соседними отметками времени.
const MARK_SAMPLES: u32 = 320;
/// То же в секундах.
const MARK_SECONDS: f32 = MARK_SAMPLES as f32 / RATE as f32;

#[cfg(test)]
mod model_tests;
#[cfg(test)]
mod text_tests;
