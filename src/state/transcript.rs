//! Что вкладка Captions показывает о речи монтажа.
use crate::captions::CaptionLength;
use crate::model::time::Time;
use std::{ops::Range, sync::Arc};

/// Модель распознавания в списке выбора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechModelView {
    /// Постоянное имя: по нему выбор запоминается.
    pub id: String,
    pub name: String,
    /// Чем она хороша.
    pub about: String,
    /// Сколько ещё скачивать, вместе с моделью слов. Ноль — всё готово к работе.
    pub missing_bytes: u64,
    /// Скачивание начинали и бросили: часть уже на диске.
    pub is_partial: bool,
    /// Писать текст уже есть чем, не хватает только модели слов.
    pub lacks_only_words: bool,
}

impl SpeechModelView {
    pub const fn is_ready(&self) -> bool {
        self.missing_bytes == 0
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub enum TranscriptStage {
    /// Ничего не идёт, и речь услышана не вся.
    #[default]
    Idle,
    Downloading {
        done: u64,
        total: u64,
    },
    /// Готовая доля, от нуля до единицы.
    Listening(f32),
    /// Вся речь монтажа услышана.
    Done,
    /// Причина словами для человека.
    Failed(String),
}

/// Есть ли на монтаже что слушать.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SpeechClips {
    #[default]
    Absent,
    /// Звук есть, но все дорожки с ним считаются музыкой.
    OnlyMusic,
    Present,
}

/// Речь открытого монтажа глазами панели. Копия дешёвая.
#[derive(Debug, Clone, Default)]
pub struct TranscriptView {
    pub models: Arc<[SpeechModelView]>,
    /// Место выбранной модели в списке.
    pub chosen: usize,
    pub stage: TranscriptStage,
    pub clips: SpeechClips,
    pub lines: Arc<[TranscriptLine]>,
    pub subtitles: SubtitlesView,
}

/// Субтитры, которые уже стоят на монтаже.
#[derive(Debug, Clone, Copy)]
pub struct SubtitlesView {
    /// Есть хоть один, пусть и набранный руками.
    pub any: bool,
    pub made_from_speech: bool,
    /// Длина нынешних субтитров, а пока их нет — подходящая кадру.
    pub length: CaptionLength,
}

impl Default for SubtitlesView {
    fn default() -> Self {
        Self {
            any: false,
            made_from_speech: false,
            length: CaptionLength::Phrases,
        }
    }
}

impl TranscriptLine {
    /// Байты слова, которое звучит в момент `at`. В паузе звучащим считается последнее сказанное.
    pub fn word_at(&self, at: Time) -> Option<Range<usize>> {
        let spoken = self.words.iter().rev().find(|word| word.start <= at)?;
        Some(spoken.text.clone())
    }
}

/// Фраза на своём месте в монтаже.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptLine {
    pub start: Time,
    pub end: Time,
    pub text: String,
    /// Модель гадала: текст стоит проверить.
    pub is_doubtful: bool,
    /// Слова в порядке текста. Пусто, пока их места не найдены.
    pub words: Vec<TranscriptWord>,
}

/// Слово фразы на своём месте в монтаже.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptWord {
    pub start: Time,
    pub end: Time,
    /// Какие байты текста фразы оно занимает, вместе со знаками препинания.
    pub text: Range<usize>,
}
