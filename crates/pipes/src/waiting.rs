//! Ожидание, которое кончается готовым ответом, сроком или обрывом из другого потока.
use std::{
    pin::pin,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Wake, Waker},
    thread::{self, Thread},
    time::Instant,
};
use tokio::task::unconstrained;

pub(crate) enum Waited<Answer> {
    Done(Answer),
    /// Срок вышел.
    Late,
    /// Ждать больше нечего: связь оборвали с этой стороны.
    Cut,
}

/// Обрыв: один раз и для всех, кто ждёт сейчас или начнёт ждать потом.
#[derive(Default)]
pub(crate) struct Cut {
    is_cut: AtomicBool,
    asleep: Mutex<Vec<Thread>>,
}

impl Cut {
    pub fn cut(&self) {
        self.is_cut.store(true, Ordering::SeqCst);
        for thread in self.asleep().iter() {
            thread.unpark();
        }
    }

    pub fn is_cut(&self) -> bool {
        self.is_cut.load(Ordering::SeqCst)
    }

    /// Пробует, пока не выйдет, и спит между попытками. `until` в прошлом — попробовать один раз.
    ///
    /// Разбудить могут раньше, чем поток уснул: тогда сон кончится сразу, и ничего не потеряется.
    pub fn wait<Answer>(
        &self,
        until: Option<Instant>,
        work: impl Future<Output = Answer>,
    ) -> Waited<Answer> {
        // Чужая программа вправе звать нас из своей задачи tokio. Та считает обращения и после сотни-другой велит уступить место
        // другим задачам, а уступить его спящий поток не может: он уснул бы навсегда.
        let mut work = pin!(unconstrained(work));
        // Записывают раньше, чем смотрят на обрыв: иначе он прошёл бы мимо.
        let _asleep = Asleep::new(self);
        let waker = Waker::from(Arc::new(Alarm(thread::current())));
        let mut context = Context::from_waker(&waker);
        loop {
            if self.is_cut() {
                return Waited::Cut;
            }
            if let Poll::Ready(answer) = work.as_mut().poll(&mut context) {
                return Waited::Done(answer);
            }
            let Some(until) = until else {
                thread::park();
                continue;
            };
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Waited::Late;
            }
            thread::park_timeout(left);
        }
    }

    fn asleep(&self) -> MutexGuard<'_, Vec<Thread>> {
        self.asleep.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Поток в списке тех, кого разбудит обрыв.
struct Asleep<'a>(&'a Cut);

impl<'a> Asleep<'a> {
    fn new(cut: &'a Cut) -> Self {
        cut.asleep().push(thread::current());
        Self(cut)
    }
}

impl Drop for Asleep<'_> {
    fn drop(&mut self) {
        let own = thread::current().id();
        let mut asleep = self.0.asleep();
        if let Some(place) = asleep.iter().position(|thread| thread.id() == own) {
            asleep.swap_remove(place);
        }
    }
}

struct Alarm(Thread);

impl Wake for Alarm {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        future::{pending, ready},
        time::Duration,
    };

    #[test]
    fn a_cut_wakes_the_one_who_waits_and_stays_for_the_next() {
        let cut = Arc::new(Cut::default());
        let sleeping = Arc::clone(&cut);
        let thread =
            thread::spawn(move || matches!(sleeping.wait(None, pending::<()>()), Waited::Cut));
        while cut.asleep().is_empty() {
            thread::yield_now();
        }
        cut.cut();
        assert!(thread.join().is_ok_and(|is_cut| is_cut));
        assert!(matches!(cut.wait(None, ready(())), Waited::Cut));
        assert!(cut.asleep().is_empty());
    }

    #[test]
    fn a_deadline_in_the_past_still_allows_one_attempt() {
        let cut = Cut::default();
        let now = Some(Instant::now());
        assert!(matches!(cut.wait(now, ready(1)), Waited::Done(1)));
        let soon = Some(Instant::now() + Duration::from_millis(30));
        assert!(matches!(cut.wait(soon, pending::<()>()), Waited::Late));
    }
}
