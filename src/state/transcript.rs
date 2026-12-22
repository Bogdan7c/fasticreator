//! Что вкладка Captions показывает о речи монтажа.
use crate::captions::CaptionLength;
use crate::model::{ids::MediaId, project::CutPlace, time::Time};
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
    pub music: MusicOnMontage,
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

impl TranscriptLine {
    /// Байты слова, которое звучит в момент `at`. В паузе звучащим считается последнее сказанное.
    pub fn word_at(&self, at: Time) -> Option<Range<usize>> {
        let mut words = self.words.iter().rev();
        let spoken = words.find(|word| word.cut.is_none() && word.start <= at)?;
        Some(spoken.text.clone())
    }

    /// Вырезана ли фраза целиком.
    pub fn is_cut(&self) -> bool {
        !self.words.is_empty() && self.words.iter().all(|word| word.cut.is_some())
    }

    /// Фраза без вырезанных слов: то, что услышит зритель. `None` — не услышит ничего.
    pub fn heard(&self) -> Option<Self> {
        if self.words.iter().all(|word| word.cut.is_none()) {
            return Some(self.clone());
        }
        if self.is_cut() {
            return None;
        }
        let mut heard = Self {
            text: String::with_capacity(self.text.len()),
            words: Vec::with_capacity(self.words.len()),
            ..*self
        };
        // Место, до которого текст уже разобран.
        let mut copied = 0;
        for (index, word) in self.words.iter().enumerate() {
            let before = self.text.get(copied..word.text.start).unwrap_or_default();
            heard.text.push_str(before);
            if word.cut.is_some() {
                // Вместе со словом уходит и пробел за ним.
                let next = self.words.get(index + 1);
                copied = next.map_or(self.text.len(), |next| next.text.start);
                continue;
            }
            let start = heard.text.len();
            heard.text.push_str(&self.text[word.text.clone()]);
            heard.words.push(TranscriptWord {
                text: start..heard.text.len(),
                ..word.clone()
            });
            copied = word.text.end;
        }
        heard.text.truncate(heard.text.trim_end().len());
        Some(heard)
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
    pub said: SaidAt,
    /// Слово вырезано: здесь его можно вернуть. На монтаже оно стоит на шве и длины не имеет.
    pub cut: Option<CutPlace>,
}

/// Где в файле звучит слово.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaidAt {
    pub media: MediaId,
    pub start: Time,
    pub end: Time,
}
