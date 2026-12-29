//! Просьбы чужих программ, которые может исполнить только окно: открыть другой проект или начать новый.
use super::{Next, ReplacesProject};
use kernel::{Parting, reasons};
use protocol::{Refusal, RefusalCode};
use std::{
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    time::Duration,
};

/// Сколько ждать, пока окно возьмётся за просьбу. Не настройка: работающее окно берётся за неё со следующим кадром, а у
/// зависшего или спрятанного ждать дольше незачем.
const TAKEN_WITHIN: Duration = Duration::from_secs(10);

/// Просьба, за которую окно взялось.
pub struct Errand {
    pub next: Next,
    /// С каким проектом и с какой его работой согласились расстаться: пока просьба ждала, могло стать иначе.
    pub parting: Parting,
    pub answer: Reply,
}

/// Ответ тому, кто просил. Брошенный отвечает отказом сам.
pub struct Reply(SyncSender<Result<(), Refusal>>);

impl Reply {
    pub fn give(self, done: Result<(), Refusal>) {
        // Просивший мог уже уйти.
        let _ = self.0.send(done);
    }
}

/// Кем просьбу будит окно.
type Wake = Arc<dyn Fn() + Send + Sync>;

struct Waiting {
    number: u64,
    errand: Errand,
}

#[derive(Default)]
struct Desk {
    waiting: Vec<Waiting>,
    last: u64,
    wake: Option<Wake>,
}

pub struct Errands {
    desk: Mutex<Desk>,
    taken_within: Duration,
}

impl Default for Errands {
    fn default() -> Self {
        Self::taken_within(TAKEN_WITHIN)
    }
}

impl Errands {
    pub(super) fn taken_within(taken_within: Duration) -> Self {
        Self {
            desk: Mutex::default(),
            taken_within,
        }
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Как разбудить окно, когда просьба появится.
    pub fn wake_by(&self, wake: impl Fn() + Send + Sync + 'static) {
        self.desk().wake = Some(Arc::new(wake));
    }

    /// Окно берётся за самую давнюю. Ждать оно никого не будет: просьб обычно нет.
    pub fn take(&self) -> Option<Errand> {
        let waiting = &mut self.desk().waiting;
        (!waiting.is_empty()).then(|| waiting.remove(0).errand)
    }

    /// Сколько просьб ждёт окна.
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.desk().waiting.len()
    }

    /// Окно закрывается: ждать его некому. Каждый просивший узнаёт об этом отказом.
    pub fn give_up(&self) {
        // Отпускают их уже без замка.
        let _abandoned = std::mem::take(&mut self.desk().waiting);
    }

    fn ask(&self, next: Next, parting: Parting) -> (u64, Receiver<Result<(), Refusal>>) {
        let (answer, answered) = sync_channel(1);
        let mut desk = self.desk();
        desk.last += 1;
        let number = desk.last;
        desk.waiting.push(Waiting {
            number,
            errand: Errand {
                next,
                parting,
                answer: Reply(answer),
            },
        });
        let wake = desk.wake.clone();
        // Чужой код зовут без замка.
        drop(desk);
        if let Some(wake) = wake {
            wake();
        }
        (number, answered)
    }

    /// Забирает просьбу назад. `None` — окно уже взялось за неё.
    fn take_back(&self, number: u64) -> Option<Errand> {
        let waiting = &mut self.desk().waiting;
        let at = waiting.iter().position(|one| one.number == number)?;
        Some(waiting.remove(at).errand)
    }
}

impl ReplacesProject for Errands {
    fn replace(&self, next: Next, parting: Parting) -> Result<(), Refusal> {
        let busy = || Refusal::new(RefusalCode::Busy).because(reasons::WINDOW_BUSY);
        let (number, answered) = self.ask(next, parting);
        match answered.recv_timeout(self.taken_within) {
            Ok(done) => done,
            Err(RecvTimeoutError::Timeout) if self.take_back(number).is_some() => Err(busy()),
            // За просьбу взялись: чем она кончится, теперь дождутся.
            Err(RecvTimeoutError::Timeout) => answered.recv().unwrap_or_else(|_| Err(busy())),
            Err(RecvTimeoutError::Disconnected) => Err(busy()),
        }
    }
}
