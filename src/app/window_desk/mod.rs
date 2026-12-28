//! Окно для чужих программ: снимок того, что в нём открыто, выбрано и играет, новости о нём и просьбы к нему.
//!
//! Снимок окно кладёт на общий стол само и только тогда, когда он изменился: читающие не ждут кадра и окна не будят. Пока показ
//! идёт, место между кадрами считают от последнего измерения, а новость об одном его ходе уходит через равные промежутки.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `sight` | Что в окне сейчас, в виде, который дёшево сравнить, и перевод в слова языка |
//! | `busy` | Чем занят человек |
//! | `named` | Объекты, которые назвала программа: где они и открыты ли |
//! | `wishes` | Дорога просьбы: тот ли проект, свободен ли человек, и куда после неё целит его Delete |
//! | `showing`, `choosing`, `playing` | Сами просьбы: проверяют всё заранее и кончают той же функцией, что и рука человека |
mod busy;
mod choosing;
mod named;
mod playing;
mod showing;
mod sight;
mod wishes;

use super::EditorApp;
use crate::session::{
    project::Asker,
    window::{WindowDesk, WindowPace, WindowTold},
};
use egui::Context;
use kernel::{Cause, News};
use protocol::{
    EventBody,
    window::{WindowPart, WindowState},
};
use sight::Sight;
use std::{sync::Arc, time::Duration};

/// Перемены, о которых ещё не рассказали: новости идут не чаще заданного.
struct Untold {
    changed: Vec<WindowPart>,
    /// Чьих это рук дело. У перемен разных авторов новости разные.
    cause: Cause,
}

/// Что о себе рассказало окно.
#[derive(Default)]
pub(super) struct WindowTeller {
    /// Стол, с которого читают порт и его клиенты.
    desk: Arc<WindowDesk>,
    /// Последнее рассказанное. `None` — ещё ни разу: дверь закрыта, и слушать некому.
    known: Option<(Sight, WindowState)>,
    version: u64,
    untold: Option<Untold>,
    /// Время кадра, в котором ушла последняя новость.
    news_at: Option<f64>,
    /// Время кадра, в котором место показа измерили в последний раз.
    measured_at: Option<f64>,
}

impl WindowTeller {
    pub(super) fn desk(&self) -> &Arc<WindowDesk> {
        &self.desk
    }

    /// Пора ли, если прошлый раз был в `last`. `Err` — сколько ещё ждать.
    fn is_due(last: Option<f64>, every: Duration, now: f64) -> Result<(), Duration> {
        let Some(last) = last else { return Ok(()) };
        let left = every.as_secs_f64() - (now - last);
        if left <= 0.0 {
            return Ok(());
        }
        Err(Duration::try_from_secs_f64(left).unwrap_or(every))
    }
}

impl EditorApp {
    /// Рассказывает, если что-то изменилось. В покое это одно сравнение, а при закрытой двери — ничего.
    pub(super) fn tell_window(&mut self, context: &Context) {
        let window = self.controller.line_for_reading().1.client();
        self.tell_window_because(context, Cause::client(window));
    }

    /// То же сразу после исполненной просьбы: её автор прочитает в снимке то, чего добился.
    pub(super) fn tell_window_after(&mut self, context: &Context, by: &Asker) {
        self.tell_window_because(context, Cause::operation(by.client, by.operation.clone()));
    }

    fn tell_window_because(&mut self, context: &Context, cause: Cause) {
        let settings = self.workspace.settings();
        // Снимок готов раньше, чем дверь впустит первого: за открывающейся дверью ждать первого кадра не приходится.
        if !settings.door.lets_someone_in() && !self.door.is_open() {
            return;
        }
        let pace = settings.clients.of_window();
        let now = context.input(|input| input.time);
        let known = self.window_teller.known.take();
        let sight = self.window_sight(context, known.as_ref().map(|(sight, _)| sight));
        let changed = match &known {
            Some((former, _)) => sight.changed_since(former),
            None => sight::EVERY_PART.to_vec(),
        };
        let teller = &self.window_teller;
        let is_walking = sight.is_walking();
        let is_step =
            is_walking && WindowTeller::is_due(teller.measured_at, pace.playhead, now).is_ok();
        // Перемена, которой в снимке не видно: показ ждёт кадра или снова пошёл. Место считают уже иначе.
        let is_paced = known
            .as_ref()
            .is_none_or(|(former, _)| former.is_paced_like(&sight));
        let is_first = known.is_none();
        if changed.is_empty() && is_paced && !is_step {
            self.window_teller.known = known;
            return self.send_window_news(context, pace, now);
        }
        let teller = &mut self.window_teller;
        teller.version += u64::from(!changed.is_empty());
        teller.measured_at = Some(now);
        let state = match known {
            // Место показа меняется часто, а всё остальное при этом прежнее.
            Some((_, state)) if changed.is_empty() => WindowState {
                player: self.player_told(&sight),
                ..state
            },
            _ => self.window_told(&sight),
        };
        let walk = self.playback.walk();
        self.window_teller.desk.tell(WindowTold {
            state: state.clone(),
            walk,
        });
        self.window_teller.known = Some((sight, state));
        if is_first {
            // Первый снимок — не перемена.
            return;
        }
        if is_step && changed.is_empty() {
            self.note_untold(vec![WindowPart::Player], cause);
        } else if !changed.is_empty() {
            self.note_untold(changed, cause);
        }
        self.send_window_news(context, pace, now);
    }

    /// Складывает перемену к ещё не рассказанным. Чужое к своему не складывают: иначе новость назвала бы не того автора.
    fn note_untold(&mut self, changed: Vec<WindowPart>, cause: Cause) {
        let is_foreign = |untold: &Untold| untold.cause != cause;
        if self.window_teller.untold.as_ref().is_some_and(is_foreign) {
            self.publish_untold();
        }
        let untold = self.window_teller.untold.get_or_insert(Untold {
            changed: Vec::new(),
            cause,
        });
        untold.changed.extend(changed);
        untold.changed.sort();
        untold.changed.dedup();
    }

    /// Отправляет сложенное, если уже пора, а рано — просит кадр к сроку.
    fn send_window_news(&mut self, context: &Context, pace: WindowPace, now: f64) {
        if self.window_teller.untold.is_none() {
            return;
        }
        match WindowTeller::is_due(self.window_teller.news_at, pace.changes, now) {
            Ok(()) => {
                self.publish_untold();
                self.window_teller.news_at = Some(now);
            }
            Err(left) => context.request_repaint_after(left),
        }
    }

    fn publish_untold(&mut self) {
        let teller = &mut self.window_teller;
        let (Some(untold), Some((_, state))) = (teller.untold.take(), &teller.known) else {
            return;
        };
        let body = EventBody::WindowChanged {
            variant: state.place.variant,
            version: state.version,
            changed: untold.changed,
            at: state.player.at.clone(),
            is_playing: state.player.is_playing,
        };
        self.controller
            .host()
            .publish(News::new(untold.cause, body));
    }
}

#[cfg(test)]
#[path = "../window_tests/mod.rs"]
mod tests;
