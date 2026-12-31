//! Как запись в кеш расходится с его очисткой.
//!
//! Очистка закрывает полку, ждёт, пока её отпустят, стирает и открывает снова. Кто пишет, узнаёт о ней по номеру полки. Меняется он дважды: до того, как стёрт первый файл, и
//! после последнего. По первому писатель понимает, что плёнка у него в руках уже ничья, и начинает сначала. По второму забывают увиденное, пока стирали: файл ещё лежал на месте,
//! а теперь его нет. Поэтому «готово» помнят вместе с номером, и у стёртого он уже другой.
//!
//! Занимают полку на мгновение: перед новой попыткой, чтобы не начать её посреди стирания, и на время, пока готовое ищут на диске и объявляют. На всю работу занимать нельзя: она
//! ждёт и видеокарту, и конца показа, а очистка простояла бы вместе с ней.
use crate::cache_kind::CacheKind;
use std::{
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Так часто тот, кто ждёт полку, спрашивает, не велели ли ему бросить. Не настройка: будят его и раньше, как только полка свободна.
const LOOKS_EVERY: Duration = Duration::from_millis(50);

type Shelves<T> = [T; CacheKind::ALL.len()];

/// Полки кеша и те, кто с ними сейчас работает. Копия — те же полки.
#[derive(Clone, Default)]
pub struct CacheGates(Arc<Gates>);

#[derive(Default)]
struct Gates {
    shelves: Mutex<Shelves<Gate>>,
    changed: Condvar,
}

#[derive(Clone, Copy, Default)]
struct Gate {
    writers: usize,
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

    /// Закрывает эти полки и ждёт, пока их отпустят. `None` — бросить велели раньше: полки снова открыты, и на них всё по-прежнему.
    #[cfg_attr(
        not(any(test, feature = "test-support")),
        expect(dead_code, reason = "закрывать полки станет cache.clear")
    )]
    pub(crate) fn close(
        &self,
        kinds: &[CacheKind],
        should_stop: &dyn Fn() -> bool,
    ) -> Option<Closed> {
        let mut own = Shelves::<bool>::default();
        for kind in kinds {
            own[*kind as usize] = true;
        }
        let every = |all: &Shelves<Gate>, is_so: fn(&Gate) -> bool| {
            all.iter().zip(own).all(|(gate, own)| !own || is_so(gate))
        };
        // Чужая очистка тех же полок: стирают по очереди.
        let mut shelves = self.wait_until(should_stop, |all| every(all, |gate| !gate.is_closed))?;
        for (gate, _) in shelves.iter_mut().zip(own).filter(|(_, own)| *own) {
            gate.is_closed = true;
        }
        drop(shelves);
        let mut closed = Closed {
            gates: self.clone(),
            own,
            has_begun: false,
        };
        drop(self.wait_until(should_stop, |all| every(all, |gate| gate.writers == 0))?);
        closed.begin();
        Some(closed)
    }

    /// Проверке хозяина: очистка этих полок без всего остального. `erase` стирает то, что проверка на них положила.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clears(&self, kinds: &[CacheKind], erase: impl FnOnce()) {
        let _closed = self.close(kinds, &|| false);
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

/// Полки закрыты: на них стирают. Открываются сами, чем бы очистка ни кончилась.
#[cfg_attr(
    not(any(test, feature = "test-support")),
    expect(dead_code, reason = "закрывать полки станет cache.clear")
)]
pub(crate) struct Closed {
    gates: CacheGates,
    own: Shelves<bool>,
    /// Дождались ли, пока их отпустят. Нет — на них ничего и не тронули.
    has_begun: bool,
}

#[cfg_attr(
    not(any(test, feature = "test-support")),
    expect(dead_code, reason = "закрывать полки станет cache.clear")
)]
impl Closed {
    fn change(&self, change: impl Fn(&mut Gate)) {
        let mut shelves = self.gates.shelves();
        let own = shelves.iter_mut().zip(self.own).filter(|(_, own)| *own);
        own.for_each(|(gate, _)| change(gate));
    }

    fn begin(&mut self) {
        self.has_begun = true;
        self.change(|gate| gate.era += 1);
    }
}

impl Drop for Closed {
    fn drop(&mut self) {
        // Стереть успели, может быть, и половину: верить прежнему нельзя всё равно.
        let erased = u64::from(self.has_begun);
        self.change(|gate| {
            gate.is_closed = false;
            gate.era += erased;
        });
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
        let writing = gates.write(CacheKind::Cutouts, &never).unwrap();
        thread::scope(|both| {
            let clearing =
                both.spawn(|| gates.close(&[CacheKind::Cutouts, CacheKind::Covers], &never));
            let deadline = Instant::now() + PATIENCE;
            while !gates.is_closed(CacheKind::Covers) {
                assert!(Instant::now() < deadline, "полку так и не закрыли");
                thread::yield_now();
            }
            assert_eq!(gates.eras(), 0, "полку ещё пишут, и стирать рано");
            drop(gates.write(CacheKind::Frames, &never).unwrap());
            drop(writing);
            let closed = clearing.join().unwrap().unwrap();
            let begun = gates.era(CacheKind::Cutouts);
            assert_ne!(
                begun, 0,
                "писатель должен узнать раньше, чем стёрт первый файл"
            );
            assert!(gates.write(CacheKind::Cutouts, &|| true).is_none());
            let writer = both.spawn(|| gates.write(CacheKind::Cutouts, &never).unwrap().era());
            drop(closed);
            let now = writer.join().unwrap();
            assert_ne!(now, begun, "увиденное посреди стирания тоже забывают");
            assert_eq!(gates.era(CacheKind::Cutouts), now);
        });
        assert_ne!(gates.era(CacheKind::Covers), 0);
        assert_eq!(gates.era(CacheKind::Frames), 0);
    }

    /// Передумали очищать, пока ждали: полка снова открыта, и всё на ней прежнее.
    #[test]
    fn a_clearing_that_never_began_changes_nothing() {
        let gates = CacheGates::default();
        let writing = gates.write(CacheKind::Cutouts, &never).unwrap();
        assert!(gates.close(&[CacheKind::Cutouts], &|| true).is_none());
        drop(writing);
        let again = gates.write(CacheKind::Cutouts, &|| true).unwrap();
        assert_eq!(again.era(), 0);
    }

    /// Две очистки одной полки идут по очереди, и каждая заметна.
    #[test]
    fn clearings_wait_for_each_other() {
        let gates = CacheGates::default();
        let first = gates.close(&[CacheKind::Frames], &never).unwrap();
        assert!(gates.close(&[CacheKind::Frames], &|| true).is_none());
        assert!(
            gates.is_closed(CacheKind::Frames),
            "чужую полку не открывают"
        );
        drop(first);
        let before = gates.era(CacheKind::Frames);
        gates.clears(&[CacheKind::Frames], || {
            assert!(gates.is_closed(CacheKind::Frames));
        });
        assert_ne!(gates.era(CacheKind::Frames), before);
    }
}
