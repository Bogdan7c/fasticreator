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
//! | `wishes` | Дорога просьбы: тот ли проект, свободен ли человек и там ли он, где его видели |
//! | `playing` | Пустить показ и встать на время: проверяют всё заранее и кончают той же функцией, что рука |
//! | `recording` | Запись голоса по просьбе: на виду у человека, и обрывает её он |
//! | `controls` | Где стоит управление, которым делают действие, и подсветка того, на которое указали |
//! | `pointing` | Указать на что-то: подсветка, подпись и то, что человек делает, нажав на неё |
mod busy;
mod controls;
mod named;
mod playing;
mod pointing;
mod presence;
mod recording;
mod sight;
mod wishes;

pub(super) use controls::ControlDesk;
#[cfg(test)]
pub(super) use controls::PANELS_OF_DEEDS;
pub(super) use recording::AskedVoice;
pub(super) use wishes::has_person_acted;

use super::EditorApp;
use crate::session::{
    project::Asker,
    window::{WindowDesk, WindowPace, WindowTold},
};
use crate::widgets::deadline::wake_after;
use egui::Context;
use kernel::{Cause, News};
use protocol::{
    EventBody, Place, VariantId,
    window::{WindowPart, WindowState},
};
use sight::Sight;
use std::{sync::Arc, time::Duration};

/// Перемены, о которых ещё не рассказали: новости идут не чаще заданного.
struct Untold {
    changed: Vec<WindowPart>,
    /// Чьих это рук дело. У перемен разных авторов новости разные.
    cause: Cause,
    /// Каким окно было сразу после них. Рассказывают об этом позже, когда его, может быть, меняет уже другой.
    left: Left,
}

/// Окно в миг, о котором новость.
struct Left {
    variant: VariantId,
    version: u64,
    at: String,
    is_playing: bool,
}

/// Последнее рассказанное.
struct Known {
    sight: Sight,
    state: Arc<WindowState>,
}

/// Что о себе рассказало окно.
#[derive(Default)]
pub(super) struct WindowTeller {
    /// Стол, с которого читают порт и его клиенты.
    desk: Arc<WindowDesk>,
    /// `None` — ещё ни разу не рассказывали: дверь закрыта, и слушать некому.
    known: Option<Known>,
    version: u64,
    /// Снимок, с которого открыто нынешнее место.
    here_since: u64,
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

    /// Место, о котором рассказали последним. `None` — рассказывать некому.
    pub(super) fn place(&self) -> Option<&Place> {
        self.known.as_ref().map(|known| &known.state.place)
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
        self.tell_voice();
        let settings = self.workspace.settings();
        // Снимок готов раньше, чем дверь впустит первого: за открывающейся дверью ждать первого кадра не приходится.
        if !settings.door.lets_someone_in() && !self.door.is_open() {
            return;
        }
        let pace = settings.clients.of_window();
        let now = context.input(|input| input.time);
        let known = self.window_teller.known.take();
        let sight = self.window_sight(context, known.as_ref().map(|known| &known.sight));
        let changed = known.as_ref().map_or_else(
            || sight::EVERY_PART.to_vec(),
            |known| sight.changed_since(&known.sight),
        );
        let teller = &mut self.window_teller;
        let is_step = sight.is_walking()
            && WindowTeller::is_due(teller.measured_at, pace.playhead, now).is_ok();
        // Перемена, которой в снимке не видно: показ ждёт кадра или снова пошёл. Место считают уже иначе.
        let is_paced = known
            .as_ref()
            .is_none_or(|known| known.sight.is_paced_like(&sight));
        let known = match known {
            // Взгляд берут новый и тогда, когда он равен прежнему: выделение могли собрать заново, и сравнивать его каждый кадр
            // целиком незачем.
            Some(known) if changed.is_empty() && is_paced && !is_step => {
                teller.known = Some(Known { sight, ..known });
                return self.send_window_news(context, pace, now);
            }
            known => known,
        };
        let is_first = known.is_none();
        teller.version += u64::from(!changed.is_empty());
        if changed.contains(&WindowPart::Place) {
            teller.here_since = teller.version;
        }
        teller.measured_at = Some(now);
        let player = self.player_told(&sight);
        let state = match known {
            // Показ идёт, а всё остальное прежнее: снимок не переписывают, он бывает велик.
            Some(known) if changed.is_empty() => known.state,
            _ => Arc::new(self.window_told(&sight, &player)),
        };
        let left = Left {
            variant: state.place.variant,
            version: state.version,
            at: player.at.clone(),
            is_playing: player.is_playing,
        };
        self.window_teller.desk.tell(WindowTold {
            state: Arc::clone(&state),
            player,
            here_since: self.window_teller.here_since,
            walk: self.playback.walk(),
        });
        self.window_teller.known = Some(Known { sight, state });
        if is_first {
            // Первый снимок — не перемена.
            return;
        }
        if !changed.is_empty() {
            self.note_untold(changed, cause, left);
        } else if is_step {
            self.note_untold(vec![WindowPart::Player], cause, left);
        }
        self.send_window_news(context, pace, now);
    }

    /// Складывает перемену к ещё не рассказанным. Чужое к своему не складывают: иначе новость назвала бы не того автора.
    fn note_untold(&mut self, changed: Vec<WindowPart>, cause: Cause, left: Left) {
        let is_foreign = |untold: &Untold| untold.cause != cause;
        if self.window_teller.untold.as_ref().is_some_and(is_foreign) {
            self.publish_untold();
        }
        let before = self.window_teller.untold.take();
        let mut parts = before.map_or_else(Vec::new, |untold| untold.changed);
        parts.extend(changed);
        parts.sort();
        parts.dedup();
        self.window_teller.untold = Some(Untold {
            changed: parts,
            cause,
            left,
        });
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
            Err(left) => wake_after(context, left),
        }
    }

    fn publish_untold(&mut self) {
        let Some(untold) = self.window_teller.untold.take() else {
            return;
        };
        let body = EventBody::WindowChanged {
            variant: untold.left.variant,
            version: untold.left.version,
            changed: untold.changed,
            at: untold.left.at,
            is_playing: untold.left.is_playing,
        };
        self.controller
            .host()
            .publish(News::new(untold.cause, body));
    }
}

#[cfg(test)]
mod stand;
#[cfg(test)]
pub(super) use stand::StandScreen;

#[cfg(test)]
#[path = "../window_tests/mod.rs"]
mod tests;
