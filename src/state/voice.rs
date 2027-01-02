//! Что интерфейс показывает, пока идёт запись голоса.
use crate::model::ids::TrackId;
use crate::model::time::Time;
use egui::{Context, LayerId, Rect};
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

/// Слова, которые человек обязан увидеть, какими их нарисовали в этом кадре: имя программы на плашке записи или полоса с сообщением о беде. Ставит это тот, кто рисует: просьба сама по себе ничего на
/// экран не кладёт, и по ней не судят, видел ли человек, кто включает микрофон.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnWords {
    pub layer: LayerId,
    pub plate: Rect,
    /// Каждая буква имени на месте: ничего не обрезано и за край не ушло. Сообщение обрезают с конца, и главное в нём стоит первым.
    pub is_whole: bool,
}

impl DrawnWords {
    /// Не легло ли сверху что-нибудь, хотя бы на край: окно, меню, вопрос, подсказка. Спрашивают, когда кадр собран. Где лежит верхний слой, неизвестно — считается, что он сверху.
    pub fn is_uncovered(&self, context: &Context) -> bool {
        context.memory(|memory| {
            // Вопрос затемняет всё окно, а числится за ним только его табличка.
            let question = memory.top_modal_layer();
            if question.is_some_and(|question| question != self.layer) {
                return false;
            }
            let mut others = memory.areas().visible_layer_ids().into_iter();
            !others.any(|other| {
                let is_above = other != self.layer && other.order >= self.layer.order;
                let place = memory.area_rect(other.id);
                is_above && place.is_none_or(|place| place.intersects(self.plate))
            })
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
