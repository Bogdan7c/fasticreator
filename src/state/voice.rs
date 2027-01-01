//! Что интерфейс показывает, пока идёт запись голоса.
use crate::model::ids::TrackId;
use crate::model::time::Time;
use egui::{Context, LayerId, Pos2, Rect};
use media_engine::recording::LostSound;
use std::sync::Arc;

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
    /// Имя программы, которая просила записать. `None` — пишет сам человек.
    pub program: Option<Arc<str>>,
}

/// Имя программы на плашке записи, каким его нарисовали в этом кадре. Ставит это тот, кто рисует: просьба сама по себе ничего на экран не кладёт, и по ней не судят, видел ли человек, кто включает
/// микрофон.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnProgram {
    pub layer: LayerId,
    pub plate: Rect,
    /// Каждая буква имени на месте: ничего не обрезано и за край не ушло.
    pub is_whole: bool,
}

impl DrawnProgram {
    /// Не легло ли сверху что-нибудь: окно, меню, вопрос. Спрашивают, когда кадр собран.
    pub fn is_uncovered(&self, context: &Context) -> bool {
        let Rect { min, max } = self.plate;
        let corners = [min, max, Pos2::new(min.x, max.y), Pos2::new(max.x, min.y)];
        let mut looked_at = corners.into_iter().chain([self.plate.center()]);
        looked_at.all(|at| {
            let top = context.layer_id_at(at);
            top.is_none_or(|top| top == self.layer)
        })
    }
}

impl VoiceView {
    /// Микрофон включают, дубль начнётся с места `start`. `program` — кто просил, если не сам человек.
    pub fn preparing(start: Time, program: Option<Arc<str>>) -> Self {
        Self {
            program,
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
