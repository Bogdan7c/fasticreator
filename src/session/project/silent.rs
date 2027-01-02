//! Запись, которой диск не отвечает. Ждать её вечно нельзя никому: ни следующему сохранению, ни окну, которое закрывают, ни программе, которая просила.
//!
//! Записи дают срок. Вышел он, а её ждут, — от неё отступаются ([`ProjectHome::gives_up_on_silent_write`]): ядро слышит отказ, и следующую начинает другой поток. Остановить саму запись нечем, она
//! спит в системе и проснётся когда угодно. Но файла она уже не заменит: право на это спрашивают последним, под замком очереди ([`queue`](super::queue)). Нет никого, кому она мешает, — пусть пишет:
//! медленный диск — ещё не мёртвый.
use super::{
    home::{ProjectHome, whole},
    in_time::LOOKS_EVERY,
    queue::SnapshotNumber,
    saving::{Saving, StoreError},
};
use crate::{editor::SaveTicket, project_file::ProjectWriter, terminal::say};
use kernel::{Host, ProjectTurn};
use std::{
    sync::{
        Arc,
        mpsc::{RecvTimeoutError, channel},
    },
    time::{Duration, Instant},
};

/// Сколько ждут записи, которая кому-то мешает: следующему сохранению или человеку, который уходит. Не настройка: исправный диск пишет и большой проект за секунды, а зависший не отпустил бы
/// просившего никогда.
pub(super) const WRITES_END_WITHIN: Duration = Duration::from_secs(10);

/// Сколько ответа ждёт чужая программа. Не настройка: сказать ей, как человеку, «диск занят, подождите» нечем, а молчать вечно нельзя. Исправный диск, даже сетевой, успевает куда раньше.
const PROGRAM_WAITS_FOR: Duration = Duration::from_secs(60);

/// Запись, конца которой ждёт ядро.
#[derive(Debug, Clone, Copy)]
pub(super) struct InFlight {
    number: SnapshotNumber,
    ticket: SaveTicket,
    /// Когда её сочтут замолчавшей.
    pub silent_at: Instant,
}

impl InFlight {
    pub fn of(saving: &Saving) -> Self {
        Self {
            number: saving.number,
            ticket: saving.ticket(),
            silent_at: Instant::now() + saving.home.writes_end_within(),
        }
    }
}

impl ProjectHome {
    #[cfg(not(test))]
    #[expect(
        clippy::unused_self,
        reason = "в проверках срок у каждого проекта свой"
    )]
    pub(super) const fn writes_end_within(&self) -> Duration {
        WRITES_END_WITHIN
    }

    #[cfg(test)]
    pub(super) fn writes_end_within(&self) -> Duration {
        *whole(&self.0.writes_end_within)
    }

    /// Проверкам ждать настоящего срока некогда.
    #[cfg(test)]
    pub fn waits_for_writes(&self, patience: Duration) {
        *whole(&self.0.writes_end_within) = patience;
    }

    /// Отступается от записи проекта `about`, если срок её вышел: она мешает тому, кто это зовёт. `true` — мешать больше нечему.
    pub(super) fn gives_up_on_silent_write(&self, host: &Host, about: ProjectTurn) -> bool {
        let mut place = whole(&self.0.place);
        if place.turn != about {
            return false;
        }
        let is_late = |write: &mut InFlight| Instant::now() >= write.silent_at;
        let Some(silent) = place.in_flight.take_if(is_late) else {
            return false;
        };
        // Сперва отбирают право заменить файл: следующая запись начнётся, как только её пустит ядро.
        self.0.queue.gives_up_on(silent.number);
        let was_waited_for = Self::refuses(host, silent.ticket);
        place.ended += 1;
        place.claimed = None;
        place.chosen_is_tried();
        self.0.write_ended.notify_all();
        say(format_args!(
            "The disk under the project does not answer: the next save goes past it"
        ));
        was_waited_for
    }

    pub(super) fn has_given_up_on(&self, saving: &Saving) -> bool {
        self.0.queue.has_given_up_on(saving.number)
    }
}

impl Saving {
    /// Пишет файл в стороне и ждёт конца. Отступились от этой записи, пока она ждала диска, или вышел срок `patience` — отвечает [`StoreError::Silent`], а сама она файла уже не тронет.
    pub(super) fn carry_out_patiently(
        self,
        host: &Host,
        writer: Arc<dyn ProjectWriter>,
    ) -> Result<(), StoreError> {
        let saving = Arc::new(self);
        let (tell, told) = channel();
        let began = Instant::now();
        let writing = std::thread::Builder::new()
            .name("project-write".to_owned())
            .spawn({
                let (saving, host) = (saving.clone(), host.clone());
                move || {
                    // Ответа могли уже и не дождаться.
                    let _ = tell.send(saving.carry_out(&host, &*writer));
                }
            });
        if let Err(error) = writing {
            say(format_args!("The project was not written: {error}"));
        }
        loop {
            match told.recv_timeout(LOOKS_EVERY) {
                Ok(done) => return done,
                // Тот, кто писал, упал или вовсе не начал. Ядру об этом ещё не сказали.
                Err(RecvTimeoutError::Disconnected) => return Err(saving.is_cut_short(host)),
                Err(RecvTimeoutError::Timeout) if saving.home.has_given_up_on(&saving) => {
                    return Err(StoreError::Silent);
                }
                Err(RecvTimeoutError::Timeout) if began.elapsed() >= PROGRAM_WAITS_FOR => {
                    saving.home.gives_up_on_silent_write(host, saving.turn);
                    return Err(StoreError::Silent);
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
    }
}
