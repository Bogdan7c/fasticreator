//! Что вкладка Captions показывает о речи монтажа.
use crate::model::time::Time;
use std::sync::Arc;

/// Модель распознавания в списке выбора.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeechModelView {
    /// Постоянное имя: по нему выбор запоминается.
    pub id: String,
    pub name: String,
    /// Чем она хороша.
    pub about: String,
    pub bytes: u64,
    /// Сколько ещё скачивать. Ноль — модель готова к работе.
    pub missing_bytes: u64,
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
}

/// Фраза на своём месте в монтаже.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TranscriptLine {
    pub start: Time,
    pub end: Time,
    pub text: String,
    /// Модель гадала: текст стоит проверить.
    pub is_doubtful: bool,
}
