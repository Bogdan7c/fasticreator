//! Как запись в кеш расходится с его очисткой.
//!
//! Очистка закрывает полку, ждёт, пока её отпустят, стирает и открывает снова. Кто пишет, узнаёт о ней по номеру полки. Меняется он дважды: до того, как стёрт первый файл, и
//! после последнего. По первому писатель понимает, что плёнка у него в руках уже ничья, и начинает сначала. По второму забывают увиденное, пока стирали: файл ещё лежал на месте,
//! а теперь его нет. Поэтому «готово» помнят вместе с номером, и у стёртого он уже другой.
//!
//! Занимают полку на мгновение: перед новой попыткой, чтобы не начать её посреди стирания, и на время, пока готовое ищут на диске и объявляют. На всю работу занимать нельзя: она
//! ждёт и видеокарту, и конца показа, а очистка простояла бы вместе с ней.
//!
//! Экспорт — другая программа, и номера полки она не видит. Поэтому за неё полки занимает редактор: [`CacheGates::keep_for_export`] — от просьбы вывести видео до его конца.
use crate::cache_kind::CacheKind;
use std::{
    cell::Cell,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Так часто тот, кто ждёт полку, спрашивает, не велели ли ему бросить. Не настройка: будят его и раньше, как только полка свободна.
const LOOKS_EVERY: Duration = Duration::from_millis(50);

type Shelves<T> = [T; CacheKind::ALL.len()];

/// Полки кеша и те, кто с ними сейчас работает. Копия — те же полки.
#[derive(Clone, Debug, Default)]
pub struct CacheGates(Arc<Gates>);

#[derive(Debug, Default)]
struct Gates {
    shelves: Mutex<Shelves<Gate>>,
    changed: Condvar,
}

#[derive(Clone, Copy, Debug, Default)]
struct Gate {
    writers: usize,
    /// Скольким экспортам нужна эта полка.
    exports: usize,
    is_closed: bool,
    era: u64,
}

impl CacheGates {
    /// Занимает полку, пока жив ответ. Её очищают — ждёт до конца. `None` — бросить велели раньше, чем дождались.
    pub fn write(&self, kind: CacheKind, should_stop: &dyn Fn() -> bool) -> Option<Writing> {
        let mut shelves = self.wait_until(should_stop, |all| !all[kind as usize].is_closed)?;
        let gate = &mut shelves[kind as usize];
        gate.writers += 1;
        Some(Writing {
            gates: self.clone(),
            kind,
            era: gate.era,
        })
    }

    /// Номер полки. Стал другим — прежнему на ней верить нельзя. Ни диска, ни ожидания здесь нет: спрашивать можно на каждом кадре.
    pub fn era(&self, kind: CacheKind) -> u64 {
        self.shelves()[kind as usize].era
    }

    /// То же обо всех полках сразу: стало другим — какую-то из них очищали.
    pub fn eras(&self) -> u64 {
        self.shelves().iter().map(|gate| gate.era).sum()
    }

    /// Занимает для экспорта все полки, откуда он берёт готовое, пока жив ответ. Ни очистка, ни уборка их не тронут, а начатая раньше уступит. Никого не ждёт и на диск не ходит:
    /// звать можно и под кадром, в тот миг, когда просьбу взяли в очередь.
    pub fn keep_for_export(&self) -> KeptForExport {
        for gate in wanted_by_export(&mut self.shelves()) {
            gate.exports += 1;
        }
        // Очистка, которая ещё ждёт своей полки, узнаёт об этом сразу.
        self.0.changed.notify_all();
        KeptForExport {
            gates: self.clone(),
        }
    }

    /// Нужна ли полка экспорту прямо сейчас.
    pub(crate) fn is_kept_for_export(&self, kind: CacheKind) -> bool {
        self.shelves()[kind as usize].exports > 0
    }

    /// Закрывает полку и ждёт, пока её отпустят, но не дольше `patience`. Отказ — полка снова открыта, и на ней всё по-прежнему.
    pub(crate) fn close(
        &self,
        kind: CacheKind,
        patience: Duration,
        should_stop: &dyn Fn() -> bool,
    ) -> Result<Closed, NotClosed> {
        let is_late = Cell::new(false);
        let until = Instant::now() + patience;
        let gives_up = || {
            is_late.set(Instant::now() >= until);
            is_late.get() || should_stop()
        };
        let at = kind as usize;
        // Экспорт ждать нечего: он идёт и часами. Спрашивают о нём под тем же замком, под которым полку закрывают: принятый в этот самый миг её уже занял.
        let wait_for = |is_free: fn(&Gate) -> bool| {
            let shelves =
                self.wait_until(&gives_up, |all| all[at].exports > 0 || is_free(&all[at]));
            match shelves {
                Some(shelves) if shelves[at].exports > 0 => Err(NotClosed::Exporting),
                Some(shelves) => Ok(shelves),
                None if is_late.get() => Err(NotClosed::Held),
                None => Err(NotClosed::Stopped),
            }
        };
        // Чужая очистка той же полки: стирают по очереди.
        wait_for(|gate| !gate.is_closed)?[at].is_closed = true;
        let mut closed = Closed {
            gates: self.clone(),
            kind,
            has_begun: false,
        };
        let mut shelves = wait_for(|gate| gate.writers == 0)?;
        shelves[at].era += 1;
        closed.has_begun = true;
        drop(shelves);
        Ok(closed)
    }

    /// Проверке хозяина: очистка этих полок без всего остального. `erase` стирает то, что проверка на них положила.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clears(&self, kinds: &[CacheKind], erase: impl FnOnce()) {
        let close = |kind: &CacheKind| self.close(*kind, Duration::MAX / 4, &|| false).ok();
        let _closed: Vec<_> = kinds.iter().map(close).collect();
        erase();
    }

    fn shelves(&self) -> MutexGuard<'_, Shelves<Gate>> {
        let shelves = self.0.shelves.lock();
        // Под замком только счётчики: паника соседа их не портит.
        shelves.unwrap_or_else(PoisonError::into_inner)
    }

    fn wait_until(
        &self,
        should_stop: &dyn Fn() -> bool,
        is_so: impl Fn(&Shelves<Gate>) -> bool,
    ) -> Option<MutexGuard<'_, Shelves<Gate>>> {
        loop {
            let shelves = self.shelves();
            if is_so(&shelves) {
                return Some(shelves);
            }
            let waited = self.0.changed.wait_timeout(shelves, LOOKS_EVERY);
            let (shelves, _) = waited.unwrap_or_else(PoisonError::into_inner);
            if is_so(&shelves) {
                return Some(shelves);
            }
            // Спрашивают без замка: ответ бывает и не мгновенным, а полки нужны всем.
            drop(shelves);
            if should_stop() {
                return None;
            }
        }
    }
}

/// Полка занята: пока это значение живо, её не очищают.
#[must_use = "полка свободна, как только это значение пропадёт"]
pub struct Writing {
    gates: CacheGates,
    kind: CacheKind,
    era: u64,
}

impl Writing {
    /// Номер полки: с ним и помнят то, что на неё положили.
    pub const fn era(&self) -> u64 {
        self.era
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        let mut shelves = self.gates.shelves();
        let gate = &mut shelves[self.kind as usize];
        gate.writers = gate.writers.saturating_sub(1);
        drop(shelves);
        self.gates.0.changed.notify_all();
    }
}

/// Полки, нужные экспорту, заняты: пока это значение живо, готового на них не стирают. Держат его от приёма просьбы до конца видео, чем бы оно ни кончилось.
#[derive(Debug)]
#[must_use = "полки свободны, как только это значение пропадёт"]
pub struct KeptForExport {
    gates: CacheGates,
}

impl KeptForExport {
    /// Ждёт, пока с этих полок уйдёт очистка, начатая раньше: уступает она сразу, но уже стёртое экспорт обязан не застать наполовину. Зовут перед самым запуском экспорта и не
    /// под кадром. `false` — бросить велели раньше.
    #[must_use = "без этого экспорт читал бы то, что стирают"]
    pub fn settle(&self, should_stop: &dyn Fn() -> bool) -> bool {
        let is_open = |all: &Shelves<Gate>| {
            let mut own = CacheKind::ALL
                .into_iter()
                .filter(|kind| kind.is_used_by_export());
            own.all(|kind| !all[kind as usize].is_closed)
        };
        self.gates.wait_until(should_stop, is_open).is_some()
    }
}

impl Drop for KeptForExport {
    fn drop(&mut self) {
        for gate in wanted_by_export(&mut self.gates.shelves()) {
            gate.exports = gate.exports.saturating_sub(1);
        }
        self.gates.0.changed.notify_all();
    }
}

fn wanted_by_export(shelves: &mut Shelves<Gate>) -> impl Iterator<Item = &mut Gate> {
    let gates = CacheKind::ALL.into_iter().zip(shelves);
    let own = gates.filter(|(kind, _)| kind.is_used_by_export());
    own.map(|(_, gate)| gate)
}

/// Почему полку не закрыли.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotClosed {
    /// Бросить велели раньше.
    Stopped,
    /// Её так и не отпустили.
    Held,
    /// Она нужна экспорту.
    Exporting,
}

/// Полка закрыта: на ней стирают. Открывается сама, чем бы очистка ни кончилась.
#[derive(Debug)]
pub(crate) struct Closed {
    gates: CacheGates,
    kind: CacheKind,
    /// Дождались ли, пока её отпустят. Нет — на ней ничего и не тронули.
    has_begun: bool,
}

impl Drop for Closed {
    fn drop(&mut self) {
        let mut shelves = self.gates.shelves();
        let gate = &mut shelves[self.kind as usize];
        gate.is_closed = false;
        // Стереть успели, может быть, и половину: верить прежнему нельзя всё равно.
        gate.era += u64::from(self.has_begun);
        drop(shelves);
        self.gates.0.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{thread, time::Instant};

    const PATIENCE: Duration = Duration::from_secs(20);

    fn never() -> bool {
        false
    }

    impl CacheGates {
        fn is_closed(&self, kind: CacheKind) -> bool {
            self.shelves()[kind as usize].is_closed
        }
    }

    #[test]
    fn a_kind_stands_at_its_own_place() {
        for (at, kind) in CacheKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, at);
        }
    }

    /// Пишут — очистка ждёт. Очищают — ждёт писатель, и полку он получает уже другой. Соседние полки ни при чём.
    #[test]
    fn writing_and_clearing_take_turns() {
        let gates = CacheGates::default();
        let kind = CacheKind::Cutouts;
        let writing = gates.write(kind, &never).unwrap();
        thread::scope(|both| {
            let clearing = both.spawn(|| gates.close(kind, PATIENCE, &never));
            let deadline = Instant::now() + PATIENCE;
            while !gates.is_closed(kind) {
                assert!(Instant::now() < deadline, "полку так и не закрыли");
                thread::yield_now();
            }
            assert_eq!(gates.eras(), 0, "полку ещё пишут, и стирать рано");
            drop(gates.write(CacheKind::Frames, &never).unwrap());
            drop(writing);
            let closed = clearing.join().unwrap().unwrap();
            let begun = gates.era(kind);
            assert_ne!(
                begun, 0,
                "писатель должен узнать раньше, чем стёрт первый файл"
            );
            assert!(gates.write(kind, &|| true).is_none());
            let writer = both.spawn(|| gates.write(kind, &never).unwrap().era());
            drop(closed);
            let now = writer.join().unwrap();
            assert_ne!(now, begun, "увиденное посреди стирания тоже забывают");
            assert_eq!(gates.era(kind), now);
        });
        assert_eq!(gates.era(CacheKind::Frames), 0);
    }

    /// Передумали очищать или так и не дождались: полка снова открыта, и всё на ней прежнее.
    #[test]
    fn a_clearing_that_never_began_changes_nothing() {
        let gates = CacheGates::default();
        let kind = CacheKind::Cutouts;
        let writing = gates.write(kind, &never).unwrap();
        let stopped = gates.close(kind, PATIENCE, &|| true);
        assert_eq!(stopped.unwrap_err(), NotClosed::Stopped);
        let late = gates.close(kind, Duration::ZERO, &never);
        assert_eq!(late.unwrap_err(), NotClosed::Held);
        drop(writing);
        let again = gates.write(kind, &|| true).unwrap();
        assert_eq!(again.era(), 0);
    }

    /// Две очистки одной полки идут по очереди, и каждая заметна.
    #[test]
    fn clearings_wait_for_each_other() {
        let gates = CacheGates::default();
        let kind = CacheKind::Frames;
        let first = gates.close(kind, PATIENCE, &never).unwrap();
        assert!(gates.close(kind, PATIENCE, &|| true).is_err());
        assert!(gates.is_closed(kind), "чужую полку не открывают");
        drop(first);
        let before = gates.era(kind);
        gates.clears(&[kind], || assert!(gates.is_closed(kind)));
        assert_ne!(gates.era(kind), before);
    }
}
