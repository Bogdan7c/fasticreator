//! «Сохранено» значит «на диске сейчас лежит наша работа», а не «когда-то записали».
//!
//! Файл проекта меняют и мимо редактора: облако возвращает прежнюю версию, другая программа пишет своё, человек удаляет его сам, диск отключают. Поэтому, прежде чем ответить «сохранять
//! нечего» или молча расстаться с проектом, в файл смотрят. Работы там нет — о ней слышит ядро ([`Host::work_left_its_file`]), и дальше она такая же несохранённая, как и всякая правка:
//! спросят о ней везде, где спросили бы и о той. Диск не ответил — это не «да».
use super::{
    home::{ProjectHome, whole},
    in_time::within,
    names::Spot,
    queue::Silent,
};
use crate::project_file::{FileTrouble, LiesThere};
use kernel::{Host, ProjectTurn};
use std::{io::ErrorKind, time::Duration};

/// Лежит ли работа проекта там, где её оставили.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StillThere {
    /// Лежит, или файла у проекта и не было.
    Yes,
    /// Там чужое, пусто или не узнать. Ядру об этом сказано.
    No,
}

impl ProjectHome {
    /// Смотрит в файл проекта `about` и рассказывает ядру, если работы там нет. Ждёт диска сколько придётся.
    pub fn looks_into_its_file(&self, host: &Host, about: ProjectTurn) -> StillThere {
        let own = {
            let place = whole(&self.0.place);
            place.own.clone().filter(|_| place.turn == about)
        };
        let Some(own) = own else {
            return StillThere::Yes;
        };
        let number = self.0.queue.next_number();
        // Очередь держат до самого ответа ядру: своя запись, которая кончилась бы посреди, вернула бы работу в файл.
        let turn = self
            .0
            .queue
            .take(own.file.real(), number, self.writes_end_within());
        let lies = match &turn {
            Ok(_) => own.file.lies_there(),
            Err(Silent) => LiesThere::Unknown(ErrorKind::TimedOut),
        };
        if matches!(lies, LiesThere::Ours | LiesThere::NothingYet) {
            return StillThere::Yes;
        }
        self.has_left_its_file(host, about)
    }

    /// То же, но ждёт не дольше `patience`. Не дождались — работу там не видели.
    pub fn is_in_its_file(
        &self,
        host: &Host,
        about: ProjectTurn,
        patience: &dyn Fn() -> Duration,
    ) -> StillThere {
        let (home, asked) = (self.clone(), host.clone());
        let seen = within(patience, move || home.looks_into_its_file(&asked, about));
        seen.unwrap_or_else(|| self.has_left_its_file(host, about))
    }

    /// Смотрит, не прошла ли беда с файлом, и говорит, с каким. Не было её — диска не касается.
    pub(super) fn look_again(&self, host: &Host) -> Option<(Spot, FileTrouble)> {
        let own = whole(&self.0.place).own.clone()?;
        own.file.trouble()?;
        let real = own.file.real();
        let number = self.0.queue.next_number();
        // Файл держит замолчавшая запись: о беде известно то же, что и раньше.
        let trouble = match self.0.queue.take(real, number, self.writes_end_within()) {
            Ok(_turn) => {
                let trouble = own.file.look_again();
                if trouble.is_none() && own.file.is_as_we_left() {
                    // Чужую запись отменили: своя снова на месте.
                    host.work_is_back_in_its_file();
                }
                trouble
            }
            Err(Silent) => own.file.trouble(),
        };
        self.tell_trouble(host);
        Some((own.spot(), trouble?))
    }

    /// Та же беда, насколько о ней известно и без диска.
    pub(super) fn known_trouble(&self) -> Option<(Spot, FileTrouble)> {
        let own = whole(&self.0.place).own.clone()?;
        let trouble = own.file.trouble()?;
        Some((own.spot(), trouble))
    }

    /// В файле работы нет, насколько это известно. Проект за это время сменили — речь не о нём.
    pub fn has_left_its_file(&self, host: &Host, about: ProjectTurn) -> StillThere {
        let place = whole(&self.0.place);
        if place.turn != about {
            return StillThere::Yes;
        }
        host.work_left_its_file();
        place.tell_trouble(host);
        StillThere::No
    }
}
