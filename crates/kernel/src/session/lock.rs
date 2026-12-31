//! Один короткий замок и всё, что происходит вокруг него.
//!
//! Под замком — указатели, сверки и публикация. Чужой код и обход документа туда не заходят: первое проверяет сама сессия,
//! когда зовёт порт, второе — её тесты на каждом входе.
use super::{Session, state::Inside};
use crate::{reasons, record, time::Now};
use protocol::{Refusal, RefusalCode};
use std::{
    cell::Cell,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Mutex, MutexGuard},
    time::{Duration, Instant},
};

/// Сколько держали замок. Счёт ведут всегда: он стоит двух взглядов на часы.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockCost {
    pub times: u64,
    pub total: Duration,
    pub longest: Duration,
    /// Сколько раз держали меньше микросекунды, меньше двух, меньше четырёх и так далее.
    pub shorter_than: [u64; 24],
}

impl LockCost {
    fn note(&mut self, held: Duration) {
        self.times += 1;
        self.total += held;
        self.longest = self.longest.max(held);
        let doubled = held.as_micros().checked_ilog2().map_or(0, |log| log + 1);
        let last = self.shorter_than.len() - 1;
        self.shorter_than[(doubled as usize).min(last)] += 1;
    }

    /// Граница, под которой лежит такая доля всех раз: 0.99 — «почти всегда меньше».
    pub fn bound(&self, share: f64) -> Duration {
        let wanted = (self.times as f64 * share).ceil() as u64;
        let mut passed = 0;
        for (power, count) in self.shorter_than.iter().enumerate() {
            passed += count;
            if passed >= wanted {
                return Duration::from_micros(1 << power).min(self.longest);
            }
        }
        self.longest
    }
}

pub(super) struct Lock(Mutex<Inside>);

thread_local! {
    static IS_INSIDE: Cell<bool> = const { Cell::new(false) };
}

/// Под замком ли сессии этот поток. Проверкам, которые считают, что под ним делают.
pub fn is_under_lock() -> bool {
    IS_INSIDE.with(Cell::get)
}

/// Чужой код зовут только снаружи: под замком он остановил бы всех, а обратившись к сессии, остановил бы и себя.
pub(super) fn check_outside() {
    debug_assert!(!is_under_lock(), "чужой код позвали под замком сессии");
}

/// Отмечает, что поток под замком, и снимает отметку, даже если он упал.
struct Mark;

impl Mark {
    fn new() -> Self {
        IS_INSIDE.with(|inside| inside.set(true));
        Self
    }
}

impl Drop for Mark {
    fn drop(&mut self) {
        IS_INSIDE.with(|inside| inside.set(false));
    }
}

impl Lock {
    pub(super) const fn new(inside: Inside) -> Self {
        Self(Mutex::new(inside))
    }

    /// Поток, упавший под замком, мог оставить документ и историю несогласованными. Терять из-за этого работу человека
    /// нельзя, а править дальше опасно: сессия остаётся открытой для чтения и записи в файл.
    pub(super) fn enter(&self) -> MutexGuard<'_, Inside> {
        self.0.lock().unwrap_or_else(|poisoned| {
            self.0.clear_poison();
            let mut inside = poisoned.into_inner();
            inside.is_damaged = true;
            record::session_damaged();
            inside
        })
    }
}

impl Session {
    /// Вход к состоянию для всех, кто его меняет. Который час, узнают до него, а убирают за собой — после.
    pub(super) fn within<T>(&self, quick: impl FnOnce(&mut Inside, Now) -> T) -> T {
        check_outside();
        let now = self.0.ports.clock.now();
        #[cfg(test)]
        let walks = document::test_support::heavy_work_done();
        let (answer, spent) = {
            let mut inside = self.0.lock.enter();
            let _mark = Mark::new();
            let since = Instant::now();
            let answer = quick(&mut inside, now);
            let spent = inside.settle(now);
            inside.cost.note(since.elapsed());
            (answer, spent)
        };
        #[cfg(test)]
        assert_eq!(
            document::test_support::heavy_work_done(),
            walks,
            "под замком обошли документ"
        );
        // Последним отпускают и чужое — отданное в аренду, — а оно вправе и упасть, и само обратиться к сессии.
        if catch_unwind(AssertUnwindSafe(|| drop(spent))).is_err() {
            record::crashed();
        }
        answer
    }
}

impl Session {
    /// Взгляд на состояние, после которого ничего не убирают: ни чужого, ни большого здесь не освобождают и никого не зовут. Для
    /// того, кто сам стоит под чужим замком: чужое, отпущенное под ним, могло бы за этот же замок и взяться. Уберёт следующий вход.
    pub(super) fn glance<T>(&self, look: impl FnOnce(&Inside, Now) -> T) -> T {
        check_outside();
        let now = self.0.ports.clock.now();
        let mut inside = self.0.lock.enter();
        let _mark = Mark::new();
        let since = Instant::now();
        let answer = look(&inside, now);
        inside.cost.note(since.elapsed());
        answer
    }
}

/// Зовёт то, что вправе упасть: порт программы, подготовку правки с её расчётами. Падение становится отказом, документ и
/// замок оно не задевает: под замком в это время никого нет.
pub(super) fn shielded<T>(work: impl FnOnce() -> T) -> Result<T, Refusal> {
    check_outside();
    catch_unwind(AssertUnwindSafe(work)).map_err(|_| {
        record::crashed();
        Refusal::new(RefusalCode::Failed).because(reasons::CRASHED)
    })
}
