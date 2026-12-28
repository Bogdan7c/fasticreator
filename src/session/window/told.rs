//! Снимок окна, каким оно его положило, и то, что меняется в нём само: пока показ идёт, плейхед едет и между кадрами.
use crate::model::time::{TICKS_PER_SECOND, Time};
use operations::{
    Content,
    wire::{Wire, time::Moment},
};
use protocol::window::WindowState;
use std::time::Instant;

/// Как идёт показ: по этому место считают в любой миг, не дожидаясь кадра окна.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Walk {
    /// Где был плейхед.
    pub from: Time,
    /// Когда это измерили.
    pub since: Instant,
    /// Скорость. Назад — с минусом.
    pub rate: f64,
    /// Где показ кончится сам: раньше начала и позже этого места он не уйдёт.
    pub end: Time,
}

impl Walk {
    /// Место показа и идёт ли он ещё.
    fn at(&self, now: Instant) -> (Time, bool) {
        let passed = now.saturating_duration_since(self.since).as_secs_f64();
        let at = self.from.as_secs_f64() + passed * self.rate;
        let is_backward = self.rate < 0.0;
        let end = self.end.as_secs_f64();
        let is_over = if is_backward { at <= end } else { at >= end };
        let at = Time::try_from_secs_f64(at).unwrap_or(self.end);
        if is_over {
            (self.end, false)
        } else {
            (in_passing(at), true)
        }
    }
}

/// Место на ходу. К тому мигу, как его прочитают, плейхед уже дальше, поэтому точнее тысячной доли секунды оно ни к чему: иначе
/// вместо «2.214s» стояла бы дробь из миллионных.
pub fn in_passing(at: Time) -> Time {
    const MILLISECOND: i64 = TICKS_PER_SECOND / 1_000;
    Time::from_ticks(at.ticks() / MILLISECOND * MILLISECOND)
}

/// Снимок окна.
#[derive(Clone, Debug, PartialEq)]
pub struct WindowTold {
    pub state: WindowState,
    /// `None` — показ стоит.
    pub walk: Option<Walk>,
}

/// Время словами языка: «1.5s».
pub fn moment(at: Time) -> String {
    Moment::write(&at).0
}

impl WindowTold {
    /// Снимок глазами клиента в миг `now`.
    pub(super) fn seen_by(&self, content: Content, now: Instant) -> WindowState {
        let mut state = self.state.clone();
        if let Some(walk) = self.walk {
            let (at, is_playing) = walk.at(now);
            state.player.at = moment(at);
            state.player.is_playing = is_playing;
        }
        if content == Content::Hidden {
            if let Some(words) = &mut state.chosen.words {
                words.text = None;
            }
            if let Some(form) = &mut state.export {
                form.path = None;
            }
        }
        state
    }
}
