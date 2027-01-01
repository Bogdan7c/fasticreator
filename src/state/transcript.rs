//! Что вкладка Captions показывает о речи монтажа.
use crate::captions::CaptionLength;
use crate::spoken::{
    TranscriptLine,
    gaps::{FoundGaps, GapKey, GapRules},
};
use std::{collections::HashSet, sync::Arc};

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
    pub music: MusicOnMontage,
    /// `None`: инструмент закрыт.
    pub gaps: Option<GapsView>,
}

/// Инструмент, который укорачивает паузы.
#[derive(Debug, Clone)]
pub struct GapsView {
    pub rules: GapRules,
    pub found: Arc<FoundGaps>,
    /// Найденное, которое решили не трогать.
    pub skipped: Arc<HashSet<GapKey>>,
    /// Сейчас звучит монтаж, каким он станет.
    pub is_on_trial: bool,
    /// Расслышано ли всё, что в монтаже есть сейчас.
    pub is_heard: bool,
}

/// Есть ли на монтаже музыка и что с ней делать, когда вырезают слова.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MusicOnMontage {
    #[default]
    Absent,
    Present {
        /// Играет дальше целой.
        is_kept: bool,
    },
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
