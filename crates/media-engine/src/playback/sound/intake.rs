//! Как карта берёт звук из запаса. Другой дороги у неё нет, и здесь каждый взятый отсчёт посчитан: сколько раз звук переложили по
//! пути, видно в [`Hauled`](crate::audio::Hauled), а не остаётся словами.
//!
//! Работает внутри вызова карты: ни ждать, ни трогать память нельзя, см. сторожей в тестах.
use super::{CHANNELS, dial::Dial};
use rtrb::Consumer;
use std::sync::Arc;

/// Конец запаса, из которого берёт карта.
pub(super) struct Intake {
    ring: Consumer<f32>,
    dial: Arc<Dial>,
    /// Взято с прошлого отчёта. Общий счётчик трогают раз за вызов, а не на каждом отсчёте.
    taken: u64,
}

impl Intake {
    pub(super) fn new(ring: Consumer<f32>, dial: Arc<Dial>) -> Self {
        Self {
            ring,
            dial,
            taken: 0,
        }
    }

    /// Сколько отсчётов готово.
    pub(super) fn ready(&self) -> usize {
        self.ring.slots() / CHANNELS
    }

    /// Следующий отсчёт, оба канала. Запас пуст — тишина.
    pub(super) fn take(&mut self) -> [f32; CHANNELS] {
        self.taken += 1;
        [(); CHANNELS].map(|()| self.ring.pop().unwrap_or(0.0))
    }

    /// Заносит взятое в общий счёт.
    pub(super) fn report(&mut self) {
        self.dial.count_into_card(std::mem::take(&mut self.taken));
    }

    /// Выбрасывает всё, что лежит в запасе. Это не перекладка: выброшенного не услышит никто.
    pub(super) fn discard(&mut self) {
        let stale = self.ring.slots();
        if let Ok(chunk) = self.ring.read_chunk(stale) {
            chunk.commit_all();
        }
    }
}
