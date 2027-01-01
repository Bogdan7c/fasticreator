//! Запись голоса: от нажатия до дубля на монтаже.
//!
//! Микрофон включается до отсчёта, поэтому первое слово не теряется, даже если его сказали чуть
//! раньше нуля. Здесь живёт одна идущая запись; документ и проигрыватель меняет приложение.
mod placement;
#[cfg(test)]
mod tests;

pub(super) use crate::engine::recorder::is_take;
pub(super) use placement::Heard;

use crate::engine::{recorder::VoiceRun, to_project_time};
use crate::model::project::TakePlace;
use crate::model::settings::FrameRate;
use crate::model::time::Time;
use crate::state::last_choice::ChoiceTurn;
use crate::state::voice::{MicrophoneSound, PEAKS_PER_SECOND, VoiceStage, VoiceView};
use kernel::Warrant;
use media_engine::{
    error::EngineError,
    recording::{RecordingPhase, Take},
};
use protocol::ConnectorId;
use std::time::{Duration, Instant};

const COUNTDOWN_SECONDS: f64 = 3.0;
/// Сколько монтаж должен проиграть, чтобы часы карты успокоились. Привязка дальше не меняется.
const SETTLING: Duration = Duration::from_secs(1);
/// Тише этого у включённого микрофона не бывает: он всегда слышит хотя бы комнату.
const DEAD_SILENCE: f32 = 0.000_3;
/// Сколько секунд такой тишины считать неисправностью.
const DEAD_SILENCE_SECONDS: usize = 2;
/// Сколько ждать, пока допишется файл, если окно закрывается прямо сейчас.
const LAST_WAIT: Duration = Duration::from_secs(10);
/// На столько секунд звук монтажа может разойтись с привязкой, пока это незаметно на слух.
const STUTTER_SECONDS: f64 = 0.06;

/// Кто включил микрофон. Программа останавливает только своё, а человек — любое.
#[derive(Debug, Clone)]
pub(super) enum StartedBy {
    Person,
    /// Программа. Уйти и вернуться она вправе: запись всё ещё её, потому что названа коннектором. А идёт запись, пока держится
    /// разрешение, на котором о ней просили.
    Program {
        connector: ConnectorId,
        allowed: Warrant,
    },
}

impl StartedBy {
    /// Эта ли программа начала запись.
    pub(super) fn is_program(&self, own: &ConnectorId) -> bool {
        matches!(self, Self::Program { connector, .. } if connector == own)
    }

    /// Разрешение программы. У записи человека его нет: своё у него не отбирают.
    pub(super) const fn warrant(&self) -> Option<&Warrant> {
        match self {
            Self::Person => None,
            Self::Program { allowed, .. } => Some(allowed),
        }
    }
}

/// Проигрывание, под которое говорят.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Accompaniment {
    /// Монтаж играет.
    Montage,
    /// Играть нечего: монтаж пуст или плейхед в самом конце.
    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Opening,
    Counting {
        ends_at: f64,
    },
    Rolling {
        since: f64,
        accompaniment: Accompaniment,
    },
    Finishing,
}

/// Что приложение должно сделать после очередного шага.
#[derive(Debug, PartialEq)]
pub(super) enum VoiceStep {
    /// Отсчёт кончился: пора играть монтаж.
    Go,
    Done(Take),
    Failed(EngineError),
}

/// Чем кончилась запись, которой не дали следующего кадра.
pub(super) enum LastWord {
    Take(Take),
    Failed(EngineError),
    /// Диск не отвечает; файл допишется, когда сможет.
    StillSaving,
}

pub(super) struct VoiceRecording {
    run: Box<dyn VoiceRun>,
    stage: Stage,
    start: Time,
    started_by: StartedBy,
    /// На каком ходу выбора просили дубль: сперва это начало записи, а потом нажатие «стоп».
    asked: ChoiceTurn,
    /// Привязка места монтажа к часам.
    heard: Option<Heard>,
    /// Когда монтаж впервые стал слышен.
    heard_since: Option<Instant>,
    has_stuttered: bool,
    /// Когда пришёл последний столбик волны, по времени окна.
    fresh_at: f64,
}

impl VoiceRecording {
    pub(super) fn new(
        run: Box<dyn VoiceRun>,
        start: Time,
        started_by: StartedBy,
        asked: ChoiceTurn,
    ) -> Self {
        Self {
            run,
            started_by,
            asked,
            stage: Stage::Opening,
            start,
            heard: None,
            heard_since: None,
            has_stuttered: false,
            fresh_at: 0.0,
        }
    }

    pub(super) fn view(&self) -> VoiceView {
        VoiceView {
            stage: VoiceStage::Preparing,
            start: self.start,
            elapsed: Time::ZERO,
            peaks: Vec::new(),
            hidden_peaks: 0,
            track: None,
        }
    }

    pub(super) const fn started_by(&self) -> &StartedBy {
        &self.started_by
    }

    /// Говорят ли уже: до этого запись можно только отменить.
    pub(super) fn is_rolling(&self) -> bool {
        matches!(self.stage, Stage::Rolling { .. })
    }

    pub(super) fn is_finishing(&self) -> bool {
        self.stage == Stage::Finishing
    }

    /// Монтаж уже звучал во время этой записи: до того пауза означает лишь разгон.
    pub(super) fn has_played(&self) -> bool {
        self.heard_since.is_some()
    }

    /// Монтаж должен играть, пока идёт запись.
    pub(super) fn needs_playback(&self) -> bool {
        let montage = Accompaniment::Montage;
        matches!(self.stage, Stage::Rolling { accompaniment, .. } if accompaniment == montage)
    }

    /// Отсчёт кончился, монтаж пущен либо играть нечего.
    pub(super) fn roll(&mut self, accompaniment: Accompaniment, now: f64) {
        self.stage = Stage::Rolling {
            since: now,
            accompaniment,
        };
        // Пока монтаж не слышен, дубль привязан к концу отсчёта: сказанное не потеряется, даже
        // если звуковая карта так и не заиграла.
        let (position, at) = (self.start, Instant::now());
        self.heard = Some(Heard { position, at });
    }

    /// Проигрыватель сообщает, какое место монтажа слышно.
    pub(super) fn hear(&mut self, heard: Heard) {
        if !self.needs_playback() {
            return;
        }
        let first = *self.heard_since.get_or_insert(heard.at);
        if heard.at.saturating_duration_since(first) <= SETTLING {
            self.heard = Some(heard);
        } else if self
            .heard
            .is_some_and(|anchor| anchor.drift(heard) > STUTTER_SECONDS)
        {
            self.has_stuttered = true;
        }
    }

    /// Просит закончить и сохранить сказанное.
    pub(super) fn finish(&mut self, asked: ChoiceTurn) {
        // «Стоп» нажимают один раз, а дописывают файл потом.
        if !self.is_finishing() {
            self.asked = asked;
        }
        self.run.finish();
        self.stage = Stage::Finishing;
    }

    pub(super) const fn asked(&self) -> ChoiceTurn {
        self.asked
    }

    /// Бросает запись вместе с файлом.
    pub(super) fn abandon(self) {
        self.run.abandon();
    }

    /// Больше не ждёт файл: он допишется сам и останется в папке записей.
    pub(super) fn leave(self) {
        self.run.leave();
    }

    /// Монтаж доиграл: дальше говорят в тишине, и остановка проигрывателя уже ничего не значит.
    pub(super) fn outlive_montage(&mut self) {
        if let Stage::Rolling { accompaniment, .. } = &mut self.stage {
            *accompaniment = Accompaniment::Nothing;
        }
    }

    /// Звук монтажа сбивался, и сказанное после сбоя могло сдвинуться.
    pub(super) fn has_stuttered(&self) -> bool {
        self.has_stuttered
    }

    /// Обычный шаг кадра. `now` — время окна в секундах, `view` — то, что покажут панели.
    pub(super) fn advance(&mut self, now: f64, view: &mut VoiceView) -> Option<VoiceStep> {
        let fresh = self.run.peaks_after(view.peaks.len());
        if !fresh.is_empty() || !self.is_rolling() {
            self.fresh_at = now;
        }
        view.peaks.extend(fresh);
        match self.run.phase() {
            RecordingPhase::Finished(take) => return Some(VoiceStep::Done(take)),
            RecordingPhase::Failed(error) => return Some(VoiceStep::Failed(error)),
            RecordingPhase::Recording if self.stage == Stage::Opening => {
                self.stage = Stage::Counting {
                    ends_at: now + COUNTDOWN_SECONDS,
                };
            }
            RecordingPhase::Opening | RecordingPhase::Recording => {}
        }
        let mut step = None;
        view.stage = match self.stage {
            Stage::Opening => VoiceStage::Preparing,
            Stage::Counting { ends_at } if now >= ends_at => {
                view.hidden_peaks = view.peaks.len();
                step = Some(VoiceStep::Go);
                VoiceStage::Recording(MicrophoneSound::Heard)
            }
            Stage::Counting { ends_at } => {
                let left = (ends_at - now).min(COUNTDOWN_SECONDS);
                VoiceStage::Counting(left.ceil() as u32)
            }
            Stage::Rolling { since, .. } => {
                view.elapsed = Time::try_from_secs_f64(now - since).unwrap_or(view.elapsed);
                let is_stuck = now - self.fresh_at >= DEAD_SILENCE_SECONDS as f64;
                VoiceStage::Recording(if is_stuck || is_dead_silent(&view.peaks) {
                    MicrophoneSound::Missing
                } else {
                    MicrophoneSound::Heard
                })
            }
            Stage::Finishing => VoiceStage::Saving,
        };
        step
    }

    /// Место дубля. `None` — после начала ничего не сказано.
    pub(super) fn place(&self, take: &Take, rate: FrameRate) -> Option<TakePlace> {
        let heard = self.heard?;
        let length = to_project_time(take.length);
        placement::place(self.start, heard, (take.captured_at, length), rate)
    }

    /// Останавливает запись и ждёт её файл. Нужно там, где следующего кадра уже не будет.
    pub(super) fn finish_now(&mut self, asked: ChoiceTurn) -> LastWord {
        self.finish(asked);
        let patience = Instant::now() + LAST_WAIT;
        loop {
            match self.run.phase() {
                RecordingPhase::Finished(take) => return LastWord::Take(take),
                RecordingPhase::Failed(error) => return LastWord::Failed(error),
                _ if Instant::now() > patience => return LastWord::StillSaving,
                _ => std::thread::sleep(Duration::from_millis(2)),
            }
        }
    }
}

/// Последние секунды — полная тишина.
fn is_dead_silent(peaks: &[f32]) -> bool {
    let enough = DEAD_SILENCE_SECONDS * PEAKS_PER_SECOND as usize;
    let latest = peaks.len().checked_sub(enough).map(|from| &peaks[from..]);
    latest.is_some_and(|latest| latest.iter().all(|peak| *peak < DEAD_SILENCE))
}
