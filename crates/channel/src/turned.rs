//! Кого дверь не пустила. Владельцу это показывают: так находят и чужого, и свою страницу, которую забыли разрешить.
use crate::{book::Way, pass::Origin};
use protocol::ConnectorId;
use std::{
    sync::{Mutex, MutexGuard, PoisonError},
    time::SystemTime,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// Такого коннектора нет или секрет не тот.
    NotAdmitted,
    /// Страницы нет ни в одном пропуске.
    ForeignPage,
    /// Запрос пришёл к чужому имени: так бывает, когда чужой сайт выдаёт себя за этот компьютер.
    ForeignHost,
    /// Это не WebSocket или не тот адрес.
    NotOurs,
    /// Не представился вовремя.
    Late,
    /// Начал не с приветствия, прислал не сообщение или слишком длинное.
    Malformed,
    /// Свободных мест не было.
    Crowded,
    /// Чужой пользователь этого компьютера.
    ForeignUser,
    /// Пустила дверь, но не пустило ядро: другая версия языка, слишком много клиентов.
    RefusedByKernel,
}

/// Одинаковые случаи не повторяются, а считаются.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TurnedAway {
    pub why: Why,
    pub way: Way,
    pub page: Option<Origin>,
    /// Только настоящий коннектор. Имя, которого у владельца нет, не повторяют: туда по ошибке вставляют и секрет.
    pub connector: Option<ConnectorId>,
    pub times: u64,
    pub last: SystemTime,
}

/// Разных случаев в памяти. Не настройка: предел защищает от того, кто меняет имена страниц.
const KEPT: usize = 32;

#[derive(Default)]
pub(crate) struct Turned(Mutex<Vec<TurnedAway>>);

impl Turned {
    fn list(&self) -> MutexGuard<'_, Vec<TurnedAway>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn note(&self, why: Why, way: Way, page: Option<Origin>, connector: Option<ConnectorId>) {
        let mut list = self.list();
        let is_same = |known: &TurnedAway| {
            (known.why, known.way, &known.page, &known.connector) == (why, way, &page, &connector)
        };
        let known = list.iter().position(is_same).map(|at| list.remove(at));
        let times = known.map_or(0, |known| known.times) + 1;
        if list.len() >= KEPT {
            list.remove(0);
        }
        list.push(TurnedAway {
            why,
            way,
            page,
            connector,
            times,
            last: SystemTime::now(),
        });
    }

    /// Последние — в конце.
    pub fn all(&self) -> Vec<TurnedAway> {
        self.list().clone()
    }

    pub fn forget(&self) {
        self.list().clear();
    }
}
