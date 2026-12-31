//! Очередь к тому, что двоим делать незачем: скачать одну модель, сделать одну копию файла.
//!
//! Второй не спит до любого звонка и не ходит на диск проверять: он ждёт названную работу. Она отпустила — берётся сам, рассказала о себе — рассказывает
//! и он. А кончилась и не отпускает, потому что зависла вместе с диском, — второй получает честный отказ с её номером.
use super::underway::{Underway, left};
use kernel::{Waker, reasons};
use protocol::{JobId, Refusal, RefusalCode};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Как часто смотреть, жив ли сосед: зависший об этом не скажет. Не настройка: это заодно и признак жизни самого ждущего, и он обязан быть чаще
/// самого короткого предела молчания, секунды. Стоит такой взгляд ничего.
const LOOKS_EVERY: Duration = Duration::from_millis(200);

/// Кто что делает. Копия — та же самая очередь.
#[derive(Clone, Default)]
pub struct Turns(Arc<Mutex<HashMap<String, Taken>>>);

struct Taken {
    by: JobId,
    /// Сколько уже сделано, в единицах того, кто делает.
    done: u64,
    waiting: Vec<(JobId, Waker)>,
}

/// Это делают здесь, и больше нигде. Отпустили — берётся следующий. Держат очередь до тех пор, пока дело не ушло с диска и из сети, а не пока работу
/// ждут: отменённое уходит не сразу.
pub struct Turn {
    what: String,
    all: Turns,
    own: Waker,
}

impl Turn {
    /// У дела, которое идёт в чужом потоке, есть новости. Будит только свою работу.
    pub fn wake(&self) {
        self.own.wake();
    }

    /// Сделано столько. Будит тех, кто ждёт: доля у них та же.
    pub fn tell(&self, done: u64) {
        if let Some(taken) = self.all.all().get_mut(&self.what)
            && std::mem::replace(&mut taken.done, done) != done
        {
            taken.waiting.iter().for_each(|(_, waker)| waker.wake());
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let taken = self.all.all().remove(&self.what);
        let waiting = taken.into_iter().flat_map(|taken| taken.waiting);
        waiting.for_each(|(_, waker)| waker.wake());
        self.own.wake();
    }
}

impl Turns {
    fn all(&self) -> MutexGuard<'_, HashMap<String, Taken>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Берётся за `what`. Занято — ответ, кем и сколько уже сделано, а об этой работе он теперь знает и разбудит её.
    fn take(&self, what: &str, underway: &Underway<'_>) -> Result<Turn, (JobId, u64)> {
        let own = underway.job();
        let mut all = self.all();
        if let Some(taken) = all.get_mut(what) {
            if !taken.waiting.iter().any(|(job, _)| *job == own) {
                taken.waiting.push((own, underway.waker()));
            }
            return Err((taken.by, taken.done));
        }
        let taken = Taken {
            by: own,
            done: 0,
            waiting: Vec::new(),
        };
        all.insert(what.to_owned(), taken);
        Ok(Turn {
            what: what.to_owned(),
            all: self.clone(),
            own: underway.waker(),
        })
    }

    /// Ждёт, пока до `what` дойдёт очередь. `tell` слышит, сколько сделал тот, кого ждут.
    pub fn wait_for(
        &self,
        what: &str,
        underway: &Underway<'_>,
        tell: impl Fn(u64),
    ) -> Result<Turn, Refusal> {
        // С какого мига работа, которая держит очередь, кончена.
        let mut over: Option<(JobId, Instant)> = None;
        loop {
            if underway.should_stop() {
                return Err(left());
            }
            let (by, done) = match self.take(what, underway) {
                Ok(turn) => return Ok(turn),
                Err(taken) => taken,
            };
            tell(done);
            let since = match over {
                Some((job, since)) if job == by => since,
                _ => Instant::now(),
            };
            over = underway.is_over(by).then_some((by, since));
            if over.is_some() && since.elapsed() >= underway.patience() {
                let stuck = Refusal::new(RefusalCode::Busy).because(reasons::EXECUTORS_STUCK);
                return Err(stuck.with("job", by.0));
            }
            // Ждать живого соседа — не молчать.
            underway.step();
            underway.wait_for_news_within(LOOKS_EVERY);
        }
    }
}
