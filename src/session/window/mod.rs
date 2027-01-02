//! Окно редактора для чужих программ: что в нём открыто, выбрано и играет, и просьбы указать, пустить, остановить.
//!
//! Хозяин всего этого — окно. Сюда оно кладёт свой снимок, когда тот изменился, и отсюда же берёт просьбы. Чтение смотрит в
//! положенное: окна оно не будит и кадра не ждёт. У службы окна нет, и порт у неё другой — [`NoWindow`].
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `told` | Снимок окна и место показа в любой миг между кадрами |
//! | `described` | Имена, входы и права |
//! | `held` | Запись голоса, которую держит программа: остановить её можно без кадра окна |
mod described;
mod held;
#[cfg(test)]
mod tests;
mod told;

pub use held::HeldVoice;
pub use told::{Walk, WindowTold, in_passing, moment};

use super::project::{Asker, Errands};
use described::{CONTROLS, PAUSE, PLAY, POINT, RECORD, SEEK, STATE, STOP_RECORDING, VOICE};
use held::{MicrophoneLight, Stopped, VoiceBoard};
use kernel::{Acted, Actions, Asked, Reading, ReadingAsked, Readings, reasons};
use operations::Content;
use protocol::{
    Capability, ClientId, NoInput, Place, Refusal, RefusalCode, Value,
    window::{
        FindControls, PlayerPlay, PlayerSeek, PointAt, RecordVoice, VoiceRecordingState, WindowBusy,
    },
};
use serde::de::DeserializeOwned;
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Чего просят у окна.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowWish {
    Point(PointAt),
    Play(PlayerPlay),
    Pause,
    Seek(PlayerSeek),
    Record(RecordVoice),
    StopRecording,
}

impl WindowWish {
    fn read(action: &str, input: &Value) -> Result<Self, Refusal> {
        Ok(match action {
            POINT => Self::Point(parsed(input)?),
            PLAY => Self::Play(parsed(input)?),
            PAUSE => parsed::<NoInput>(input).map(|_| Self::Pause)?,
            SEEK => Self::Seek(parsed(input)?),
            RECORD => Self::Record(parsed(input)?),
            STOP_RECORDING => parsed::<NoInput>(input).map(|_| Self::StopRecording)?,
            _ => {
                let unknown = Refusal::new(RefusalCode::UnknownOperation);
                return Err(unknown.because(reasons::ACTION_UNKNOWN));
            }
        })
    }

    /// Снимок окна, по которому сверяют место. Остановить можно где угодно, а кто назвал место сам, того сверять не с чем.
    fn version(&self) -> Option<u64> {
        match self {
            Self::Point(point) if point.place.is_some() => None,
            Self::Point(point) => point.version,
            Self::Play(play) => play.version,
            Self::Seek(seek) => seek.version,
            Self::Record(record) => record.version,
            Self::Pause | Self::StopRecording => None,
        }
    }
}

/// Отказ занятого окна: просьбу можно повторить.
pub fn busy_with(busy: WindowBusy) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Busy).because(reasons::WINDOW_BUSY);
    refusal.with("doing", busy.name())
}

/// Человек ушёл из места, которое видела программа: время и номера вещей в новом месте другие.
pub fn moved_to(place: &Place) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Conflict).because(reasons::WINDOW_MOVED);
    // Адрес состоит из чисел и имён: записаться ему ничто не мешает.
    refusal.with("place", serde_json::to_value(place).unwrap_or_default())
}

/// Как часто окно рассказывает о себе. Сам снимок от этого не отстаёт: реже приходят только новости.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WindowPace {
    /// О выбранном, открытом и пущенном.
    pub changes: Duration,
    /// О ходе показа, пока он идёт.
    pub playhead: Duration,
}

/// Стол, на который окно кладёт свой снимок.
#[derive(Default)]
pub struct WindowDesk {
    told: Mutex<Option<Arc<WindowTold>>>,
    /// Запись голоса — отдельно: громкость меняется каждый кадр, а снимок окна от этого не стареет.
    voice: Mutex<VoiceRecordingState>,
    /// Чья она и слушает ли микрофон на самом деле.
    board: VoiceBoard,
}

impl WindowDesk {
    pub fn tell(&self, told: WindowTold) {
        let told = Some(Arc::new(told));
        let mut place = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        let former = std::mem::replace(&mut *place, told);
        // Прежний снимок бывает велик, и освобождают его уже без замка.
        drop(place);
        drop(former);
    }

    pub fn tell_voice(&self, told: VoiceRecordingState) {
        *self.voice.lock().unwrap_or_else(PoisonError::into_inner) = told;
    }

    fn voice(&self) -> VoiceRecordingState {
        let told = self.voice.lock().unwrap_or_else(PoisonError::into_inner);
        let mut told = told.clone();
        self.board.correct(&mut told);
        told
    }

    /// Программа просила записать голос. С этого мига она вправе и остановить запись.
    pub fn holds_voice(&self, held: &Arc<HeldVoice>) {
        self.board.hold(held);
    }

    /// Просит остановить запись этой программы и конца не ждёт. `false` — её записи нет.
    pub fn raises_stop(&self, client: ClientId) -> bool {
        self.board.raise(client).is_some()
    }

    /// Началась запись, чьей бы она ни была: индикатор её устройства.
    pub fn listens(&self, light: MicrophoneLight) {
        self.board.listens(light);
    }

    fn told(&self) -> Result<Arc<WindowTold>, Refusal> {
        let told = self.told.lock().unwrap_or_else(PoisonError::into_inner);
        let not_ready = || Refusal::new(RefusalCode::NotReady).because(reasons::WINDOW_NOT_READY);
        told.clone().ok_or_else(not_ready)
    }
}

/// За сколько человек обязан увидеть, кто включает микрофон. Спрашивают в миг просьбы: настройку могли и сменить.
pub type SeenWithin = Box<dyn Fn() -> Duration + Send + Sync>;

/// Порт живого окна. Ядру он даёт и чтение, и действия.
pub struct WindowPort {
    desk: Arc<WindowDesk>,
    errands: Arc<Errands>,
    seen_within: SeenWithin,
}

impl WindowPort {
    pub fn new(desk: Arc<WindowDesk>, errands: Arc<Errands>, seen_within: SeenWithin) -> Self {
        Self {
            desk,
            errands,
            seen_within,
        }
    }
}

impl WindowPort {
    /// Где управление, знает только нарисованный кадр. Остальные чтения окна не будят, а это — будит.
    fn find_controls(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let wanted: FindControls = parsed(asked.input)?;
        let place = self.desk.told()?.place_seen_at(None)?;
        let mut found = self
            .errands
            .ask_where(wanted, asked.frozen.project, place)?;
        if asked.content == Content::Hidden {
            found.shown.iter_mut().for_each(|own| own.label = None);
        }
        Ok(Reading {
            items: serde_json::to_value(found).map_err(|_| Refusal::new(RefusalCode::Failed))?,
            next: None,
        })
    }
}

impl Actions for WindowPort {
    fn list(&self) -> Vec<Capability> {
        described::actions()
    }

    /// Судят по последнему снимку: будить окно ради вопроса «можно ли» незачем. Последнее слово — у него самого.
    fn ready(&self, action: &str) -> Result<(), Refusal> {
        match self.desk.told()?.state.busy {
            // Чья это запись, узнают дальше: свою программа остановить вправе, чем бы человек ни был занят.
            _ if action == STOP_RECORDING => Ok(()),
            Some(WindowBusy::VoiceRecording) if self.desk.board.is_over_unseen() => Ok(()),
            Some(busy) if described::waits_for_the_hand(action) => Err(busy_with(busy)),
            _ => Ok(()),
        }
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        let wish = WindowWish::read(action, input)?;
        if wish == WindowWish::StopRecording {
            match self.desk.board.stop(asked.client, self.errands.patience()) {
                Stopped::Yes => {
                    // Дубль ставит окно, и ждать его кадра программе незачем.
                    self.errands.wake_window();
                    return Ok(Acted::Done(Value::Null));
                }
                Stopped::StillListening => {
                    self.errands.wake_window();
                    return Err(busy_with(WindowBusy::VoiceRecording));
                }
                Stopped::NotOwn => {}
            }
        }
        let by = Asker {
            client: asked.client,
            operation: asked.operation.clone(),
            project: asked.project,
            allowed: asked.warrant.clone(),
            place: self.desk.told()?.place_seen_at(wish.version())?,
        };
        if let WindowWish::Record(_) = wish {
            let within = (self.seen_within)();
            let done = self.errands.ask_window_in_sight(wish, by, within);
            if done.is_err() {
                self.desk.board.is_refused(&asked.operation);
            }
            done?;
        } else {
            self.errands.ask_window(wish, by)?;
        }
        Ok(Acted::Done(Value::Null))
    }
}

impl Readings for WindowPort {
    fn list(&self) -> Vec<Capability> {
        described::readings()
    }

    fn ready(&self, _: &str) -> Result<(), Refusal> {
        self.desk.told().map(drop)
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        if asked.query == CONTROLS {
            return self.find_controls(asked);
        }
        parsed::<NoInput>(asked.input)?;
        let items = if asked.query == VOICE {
            serde_json::to_value(self.desk.voice())
        } else {
            let mut state = self.desk.told()?.seen_by(asked.content, Instant::now());
            if state.busy == Some(WindowBusy::VoiceRecording) && self.desk.board.is_over_unseen() {
                state.busy = None;
            }
            serde_json::to_value(state)
        };
        Ok(Reading {
            items: items.map_err(|_| Refusal::new(RefusalCode::Failed))?,
            next: None,
        })
    }
}

/// Редактор без окна. В списке возможностей этого нет, а спросили прямо — причина названа.
pub struct NoWindow;

pub(super) fn absent() -> Refusal {
    Refusal::new(RefusalCode::Unavailable).because(reasons::WINDOW_ABSENT)
}

impl Actions for NoWindow {
    fn list(&self) -> Vec<Capability> {
        Vec::new()
    }

    fn why_absent(&self, action: &str) -> Option<Refusal> {
        described::is_action(action).then(absent)
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        Err(absent())
    }
}

impl Readings for NoWindow {
    fn list(&self) -> Vec<Capability> {
        Vec::new()
    }

    fn why_absent(&self, query: &str) -> Option<Refusal> {
        [STATE, VOICE, CONTROLS].contains(&query).then(absent)
    }

    fn read(&self, _: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        Err(absent())
    }
}

/// Разбирает вход. Просьбе без условий входа не присылают.
pub(super) fn parsed<T: DeserializeOwned>(input: &Value) -> Result<T, Refusal> {
    let nothing = Value::Object(serde_json::Map::new());
    let input = if input.is_null() { &nothing } else { input };
    T::deserialize(input).map_err(|error| {
        let refusal = Refusal::new(RefusalCode::Malformed).because(reasons::MESSAGE_MALFORMED);
        refusal.in_field("input").with("why", error.to_string())
    })
}
