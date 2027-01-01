//! Что интерфейс показывает, пока идёт запись голоса.
use crate::model::ids::TrackId;
use crate::model::time::Time;
use media_engine::recording::LostSound;

/// Столбиков волны в секунде.
pub const PEAKS_PER_SECOND: u32 = media_engine::recording::PEAKS_PER_SECOND;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceStage {
    /// Микрофон включается.
    Preparing,
    /// Столько секунд осталось до начала.
    Counting(u32),
    Recording(MicrophoneSound),
    /// Микрофон закрывают, а файл дописывается: дубль сейчас встанет на монтаж.
    Saving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicrophoneSound {
    Heard,
    /// Давно полная тишина: микрофон выключен или выбран не тот.
    Missing,
}

/// Идущая запись глазами панелей.
#[derive(Debug, Clone)]
pub struct VoiceView {
    pub stage: VoiceStage,
    /// Место монтажа, с которого начинается дубль.
    pub start: Time,
    /// Сколько уже записано после начала.
    pub elapsed: Time,
    /// Вся волна файла вместе с отсчётом.
    pub peaks: Vec<f32>,
    /// Сколько столбиков пришлось на отсчёт: на дорожке их не видно.
    pub hidden_peaks: usize,
    /// Дорожка, на которую встанет дубль. `None` — для него появится новая внизу.
    pub track: Option<TrackId>,
    /// Сколько сказанного уже пропало.
    pub lost: LostSound,
}

impl VoiceView {
    /// Микрофон включают, дубль начнётся с места `start`.
    pub fn preparing(start: Time) -> Self {
        Self {
            stage: VoiceStage::Preparing,
            start,
            elapsed: Time::ZERO,
            peaks: Vec::new(),
            hidden_peaks: 0,
            track: None,
            lost: LostSound::default(),
        }
    }

    /// Волна самого дубля, без отсчёта.
    pub fn shown_peaks(&self) -> &[f32] {
        self.peaks.get(self.hidden_peaks..).unwrap_or_default()
    }
}

/// Очистка голоса клипа, пока чистого звука ещё нет.
#[derive(Debug, Clone, PartialEq)]
pub enum VoiceCleaningView {
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    /// Причина словами для человека.
    Failed(String),
}

impl VoiceCleaningView {
    /// Чем меньше, тем важнее показать: неудача важнее ожидания, долгое ожидание — короткого.
    pub fn readiness(&self) -> f32 {
        match self {
            Self::Working(share) => *share,
            Self::Failed(_) => -1.0,
        }
    }
}
