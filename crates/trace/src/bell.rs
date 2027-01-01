//! Звонок спящему читателю: пока в журнал ничего не кладут, забирать нечего, и просыпаться по часам незачем.
//!
//! Пишущему он стоит одного чтения отметки «кто-то спит». Будит только первая запись после тишины — без ожидания и без памяти, как и сам
//! [`Thread::unpark`], поэтому это можно и потоку звука.
//!
//! # Почему запись не проспят
//!
//! * засыпающий: отметка «сплю» → взгляд на кольца;
//! * пишущий: отметка «кладу» (см. [`Boundary`](crate::boundary::Boundary)) → укладка → чтение отметки «сплю».
//!
//! Все четыре шага — SeqCst, поэтому у них есть общий порядок. Если пишущий «сплю» не увидел, его чтение стоит раньше неё, а «кладу» — ещё
//! раньше: засыпающий увидит начатую запись и спать не ляжет. О новом кольце то же говорит барьер.
//!
//! Список спящих пишущий не ждёт. Занят он, когда его меняет другой пишущий — тот и разбудит всех — или засыпающий. Засыпающий смотрит на кольца
//! уже после списка, увидит эту запись и разбудит остальных сам: [`Bell::pass_on`].
use crate::recorder::Recorder;
use std::{
    fmt,
    sync::{
        Mutex, MutexGuard, PoisonError, TryLockError,
        atomic::{AtomicBool, Ordering, fence},
    },
    thread::{self, Thread, ThreadId},
    time::Duration,
};

#[derive(Default)]
pub(crate) struct Bell {
    is_anyone_asleep: AtomicBool,
    sleepers: Mutex<Vec<Thread>>,
}

impl Bell {
    /// Шаг засыпающего: с этого мига первая же запись разбудит нынешний поток. На кольца смотрят только после него.
    pub fn listen(&self) {
        {
            let mut sleepers = self.sleepers();
            sleepers.push(thread::current());
            // Под замком: пишущий, который список опустошил, снимает отметку тоже под ним и этой уже не сотрёт.
            self.is_anyone_asleep.store(true, Ordering::SeqCst);
        }
        fence(Ordering::SeqCst);
    }

    /// Шаг пишущего. Зовут, когда запись уже лежит целиком: разбуженному будет что прочесть.
    #[inline]
    pub fn ring(&self) {
        if self.is_anyone_asleep.load(Ordering::SeqCst) {
            self.wake_without_waiting();
        }
    }

    #[cold]
    fn wake_without_waiting(&self) {
        fence(Ordering::SeqCst);
        match self.sleepers.try_lock() {
            Ok(sleepers) => self.wake(sleepers),
            Err(TryLockError::Poisoned(sleepers)) => self.wake(sleepers.into_inner()),
            Err(TryLockError::WouldBlock) => {}
        }
    }

    /// Засыпающий увидел запись и спать не ложится. Тот, кто её положил, мог застать список занятым, и остальных будят отсюда.
    pub fn pass_on(&self) {
        let own = thread::current().id();
        let mut sleepers = self.sleepers();
        sleepers.retain(|sleeper| sleeper.id() != own);
        self.wake(sleepers);
    }

    /// Поток проснулся сам. Разбуженного звонком в списке уже нет.
    fn leave(&self, own: ThreadId) {
        if !self.is_anyone_asleep.load(Ordering::SeqCst) {
            return;
        }
        let mut sleepers = self.sleepers();
        sleepers.retain(|sleeper| sleeper.id() != own);
        if sleepers.is_empty() {
            self.is_anyone_asleep.store(false, Ordering::SeqCst);
        }
    }

    fn wake(&self, mut sleepers: MutexGuard<'_, Vec<Thread>>) {
        self.is_anyone_asleep.store(false, Ordering::SeqCst);
        sleepers.drain(..).for_each(|sleeper| sleeper.unpark());
    }

    /// Под замком только переставляют готовое: упавший поток оставил после себя целый список.
    fn sleepers(&self) -> MutexGuard<'_, Vec<Thread>> {
        self.sleepers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Право уснуть до первой новой записи. Берут его у [`Reader::nap`](crate::Reader::nap), а сам читатель на время сна свободен.
#[must_use = "сон начинается с `sleep`"]
pub struct Nap {
    recorder: Recorder,
    sleeper: ThreadId,
}

impl Nap {
    /// Нынешний поток уже в списке спящих.
    pub(crate) fn of_this_thread(recorder: Recorder) -> Self {
        Self {
            recorder,
            sleeper: thread::current().id(),
        }
    }

    /// Спит, пока в журнал не напишут, поток не разбудят [`unpark`](Thread::unpark) или не выйдет срок. `None` — срока нет. Проснуться может и
    /// раньше: кто спал, смотрит на журнал заново. Зовёт тот же поток, который взял право.
    pub fn sleep(self, at_most: Option<Duration>) {
        debug_assert_eq!(thread::current().id(), self.sleeper);
        match at_most {
            Some(length) => thread::park_timeout(length),
            None => thread::park(),
        }
    }
}

impl Drop for Nap {
    fn drop(&mut self) {
        self.recorder.lanes().bell().leave(self.sleeper);
    }
}

impl fmt::Debug for Nap {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut words = formatter.debug_struct("Nap");
        words.field("sleeper", &self.sleeper);
        words.finish_non_exhaustive()
    }
}
