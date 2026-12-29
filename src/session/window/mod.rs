//! Окно редактора для чужих программ: что в нём открыто, выбрано и играет, и просьбы показать, указать, пустить.
//!
//! Хозяин всего этого — окно. Сюда оно кладёт свой снимок, когда тот изменился, и отсюда же берёт просьбы. Чтение смотрит в
//! положенное: окна оно не будит и кадра не ждёт. У службы окна нет, и порт у неё другой — [`NoWindow`].
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `told` | Снимок окна и место показа в любой миг между кадрами |
//! | `described` | Имена, входы и права |
mod described;
#[cfg(test)]
mod tests;
mod told;

pub use told::{Walk, WindowTold, in_passing, moment};

use super::project::{Asker, Errands};
use described::{LISTEN, PAUSE, PLAY, POINT, SEEK, SHOW, STATE};
use kernel::{Acted, Actions, Asked, Reading, ReadingAsked, Readings, reasons};
use protocol::{
    Capability, NoInput, Place, Refusal, RefusalCode, Value,
    window::{PlayerPlay, PlayerSeek, PointAt, SeenWindow, WindowBusy, WindowShow},
};
use serde::de::DeserializeOwned;
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Чего просят у окна.
#[derive(Clone, Debug, PartialEq)]
pub enum WindowWish {
    Show(WindowShow),
    Point(PointAt),
    Play(PlayerPlay),
    Pause(SeenWindow),
    Seek(PlayerSeek),
    ListenWithoutGaps(SeenWindow),
}

impl WindowWish {
    fn read(action: &str, input: &Value) -> Result<Self, Refusal> {
        Ok(match action {
            SHOW => Self::Show(parsed(input)?),
            POINT => Self::Point(parsed(input)?),
            PLAY => Self::Play(parsed(input)?),
            PAUSE => Self::Pause(parsed(input)?),
            SEEK => Self::Seek(parsed(input)?),
            LISTEN => Self::ListenWithoutGaps(parsed(input)?),
            _ => {
                let unknown = Refusal::new(RefusalCode::UnknownOperation);
                return Err(unknown.because(reasons::ACTION_UNKNOWN));
            }
        })
    }

    /// Снимок окна, на который смотрел просивший.
    const fn version(&self) -> Option<u64> {
        match self {
            Self::Show(show) => show.version,
            Self::Point(point) => point.version,
            Self::Play(play) => play.version,
            Self::Seek(seek) => seek.version,
            Self::Pause(seen) | Self::ListenWithoutGaps(seen) => seen.version,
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
pub struct WindowDesk(Mutex<Option<Arc<WindowTold>>>);

impl WindowDesk {
    pub fn tell(&self, told: WindowTold) {
        let told = Some(Arc::new(told));
        let mut place = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let former = std::mem::replace(&mut *place, told);
        // Прежний снимок бывает велик, и освобождают его уже без замка.
        drop(place);
        drop(former);
    }

    fn told(&self) -> Result<Arc<WindowTold>, Refusal> {
        let told = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let not_ready = || Refusal::new(RefusalCode::NotReady).because(reasons::WINDOW_NOT_READY);
        told.clone().ok_or_else(not_ready)
    }
}

/// Порт живого окна. Ядру он даёт и чтение, и действия.
pub struct WindowPort {
    desk: Arc<WindowDesk>,
    errands: Arc<Errands>,
}

impl WindowPort {
    pub fn new(desk: Arc<WindowDesk>, errands: Arc<Errands>) -> Self {
        Self { desk, errands }
    }
}

impl Actions for WindowPort {
    fn list(&self) -> Vec<Capability> {
        described::actions()
    }

    /// Судят по последнему снимку: будить окно ради вопроса «можно ли» незачем. Последнее слово — у него самого.
    fn ready(&self, action: &str) -> Result<(), Refusal> {
        match self.desk.told()?.state.busy {
            Some(busy) if described::waits_for_the_hand(action) => Err(busy_with(busy)),
            _ => Ok(()),
        }
    }

    fn perform(&self, asked: &Asked, action: &str, input: &Value) -> Result<Acted, Refusal> {
        let wish = WindowWish::read(action, input)?;
        let by = Asker {
            client: asked.client,
            operation: asked.operation.clone(),
            project: asked.project,
            place: self.desk.told()?.place_seen_at(wish.version())?,
        };
        self.errands.ask_window(wish, by)?;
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
        parsed::<NoInput>(asked.input)?;
        let state = self.desk.told()?.seen_by(asked.content, Instant::now());
        let items = serde_json::to_value(state);
        Ok(Reading {
            items: items.map_err(|_| Refusal::new(RefusalCode::Failed))?,
            next: None,
        })
    }
}

/// Редактор без окна. В списке возможностей этого нет, а спросили прямо — причина названа.
pub struct NoWindow;

fn absent() -> Refusal {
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
        (query == STATE).then(absent)
    }

    fn read(&self, _: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        Err(absent())
    }
}

/// Разбирает вход. Просьбе без условий входа не присылают.
fn parsed<T: DeserializeOwned>(input: &Value) -> Result<T, Refusal> {
    let nothing = Value::Object(serde_json::Map::new());
    let input = if input.is_null() { &nothing } else { input };
    T::deserialize(input).map_err(|error| {
        let refusal = Refusal::new(RefusalCode::Malformed).because(reasons::MESSAGE_MALFORMED);
        refusal.in_field("input").with("why", error.to_string())
    })
}
