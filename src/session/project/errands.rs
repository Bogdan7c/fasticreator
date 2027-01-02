//! Просьбы чужих программ, которые может исполнить только окно: открыть другой проект, указать, пустить. Очередь на всех
//! одна, поэтому исполняют их в том порядке, в каком просили.
use super::{Leaving, Next, ReplacesProject};
use crate::session::window::WindowWish;
use kernel::{ProjectTurn, Warrant, reasons};
use protocol::{
    ClientId, OperationId, Place, Refusal, RefusalCode,
    window::{FindControls, FoundControls},
};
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

/// Кто просит окно, под каким ключом и при каком проекте ему это разрешили.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asker {
    pub client: ClientId,
    pub operation: OperationId,
    /// Пока просьба ждала, мог открыться другой проект: она не о нём.
    pub project: ProjectTurn,
    /// На чьём праве просят. Берёт его тот, чьё дело продолжается и после ответа: запись с микрофона. Заведено при приёме
    /// просьбы: право, отобранное и возвращённое, пока просьба ждала окна, её не оживляет.
    pub allowed: Option<Warrant>,
    /// Что было в окне открыто, когда просили: время и номера вещей в другом месте другие.
    pub place: Place,
}

/// Чего хотят от окна.
pub enum Wish {
    /// Поменять открытый проект.
    Project {
        next: Next,
        /// С каким проектом и с какой его работой согласились расстаться: пока просьба ждала, могло стать иначе.
        leaving: Leaving,
    },
    /// Указать, пустить, остановить. Документ от этого не меняется.
    Window { wish: Box<WindowWish>, by: Asker },
    /// Найти управление. Найденное окно кладёт в `found` раньше, чем отвечает.
    Find(Box<Finding>),
}

/// Какое управление ищут и где его видела программа.
pub struct Finding {
    pub wanted: FindControls,
    pub project: ProjectTurn,
    pub place: Place,
    pub found: Arc<Mutex<FoundControls>>,
}

/// Просьба, за которую окно взялось.
pub struct Errand {
    pub wish: Wish,
    pub answer: Reply,
}

/// Ответ тому, кто просил. Брошенный отвечает отказом сам.
pub struct Reply {
    answer: SyncSender<Result<(), Refusal>>,
    bond: Arc<Mutex<Bond>>,
    obstacle: Obstacle,
}

/// Что мешает окну начать прямо сейчас. Пусто — ничего известного: кадров у него, похоже, нет.
type Obstacle = Arc<Mutex<Option<Refusal>>>;

/// Кто успел первым: окно начать или просивший уйти. Решают это один раз.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bond {
    Open,
    /// Окно начало, и просивший дождётся конца.
    Begun,
    /// Просивший ушёл ни с чем. Начинать уже нельзя.
    GivenUp,
}

/// Меняет ещё не решённое. `false` — другая сторона успела раньше.
fn settle(bond: &Mutex<Bond>, next: Bond) -> bool {
    let mut bond = bond.lock().unwrap_or_else(PoisonError::into_inner);
    let is_open = *bond == Bond::Open;
    if is_open {
        *bond = next;
    }
    is_open
}

impl Reply {
    pub fn give(self, done: Result<(), Refusal>) {
        // Просивший мог уже уйти.
        let _ = self.answer.send(done);
    }

    /// Начинает то, чего просивший ждёт лишь до срока. `false` — срок вышел, и ему уже отказали.
    pub fn begin(&self) -> bool {
        settle(&self.bond, Bond::Begun)
    }

    /// Выйдет срок — просивший узнает эту причину, а не общую.
    pub fn is_held_up_by(&self, obstacle: Option<Refusal>) {
        *self.obstacle.lock().unwrap_or_else(PoisonError::into_inner) = obstacle;
    }

    pub fn is_given_up(&self) -> bool {
        *self.bond.lock().unwrap_or_else(PoisonError::into_inner) == Bond::GivenUp
    }
}

/// Поставленная просьба глазами того, кто её поставил.
struct Asked {
    number: u64,
    answered: Receiver<Result<(), Refusal>>,
    bond: Arc<Mutex<Bond>>,
    obstacle: Obstacle,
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

    /// Дольше этого просьба не ждёт.
    #[cfg(test)]
    pub fn for_tests(taken_within: Duration) -> Self {
        Self::taken_within(taken_within)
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

    fn put(&self, wish: Wish) -> Asked {
        let (answer, answered) = sync_channel(1);
        let bond = Arc::new(Mutex::new(Bond::Open));
        let obstacle = Obstacle::default();
        let mut desk = self.desk();
        desk.last += 1;
        let number = desk.last;
        desk.waiting.push(Waiting {
            number,
            errand: Errand {
                wish,
                answer: Reply {
                    answer,
                    bond: bond.clone(),
                    obstacle: obstacle.clone(),
                },
            },
        });
        drop(desk);
        self.wake();
        Asked {
            number,
            answered,
            bond,
            obstacle,
        }
    }

    /// Сколько ждать окна, прежде чем сказать, что оно занято.
    pub const fn patience(&self) -> Duration {
        self.taken_within
    }

    /// Окну есть на что взглянуть, хотя просить его не о чем.
    pub fn wake_window(&self) {
        self.wake();
    }

    fn wake(&self) {
        // Чужой код зовут без замка.
        let wake = self.desk().wake.clone();
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Забирает просьбу назад. `None` — окно уже взялось за неё.
    fn take_back(&self, number: u64) -> Option<Errand> {
        let waiting = &mut self.desk().waiting;
        let at = waiting.iter().position(|one| one.number == number)?;
        Some(waiting.remove(at).errand)
    }

    /// Просит окно и ждёт ответа. Окно о проекте уже знает всё, что программа видела, когда просила.
    pub fn ask_window(&self, wish: WindowWish, by: Asker) -> Result<(), Refusal> {
        let wish = Box::new(wish);
        self.ask(Wish::Window { wish, by })
    }

    /// То же о том, что окно начинает только на глазах у человека. Не начало за `within` — окна не видно: отказ, и начать оно уже не вправе. Кадра этот срок не ждёт, поэтому верен он и для окна,
    /// которому система кадров не даёт.
    pub fn ask_window_in_sight(
        &self,
        wish: WindowWish,
        by: Asker,
        within: Duration,
    ) -> Result<(), Refusal> {
        let wish = Box::new(wish);
        self.ask_until_begun(Wish::Window { wish, by }, within, || {
            Refusal::new(RefusalCode::Unavailable).because(reasons::WINDOW_HIDDEN)
        })
    }

    /// Спрашивает окно, где стоит управление. Видно это на следующем кадре, а у свёрнутого окна его не будет: тогда отказ приходит по сроку.
    pub fn ask_where(
        &self,
        wanted: FindControls,
        project: ProjectTurn,
        place: Place,
    ) -> Result<FoundControls, Refusal> {
        let found = Arc::<Mutex<FoundControls>>::default();
        let finding = Finding {
            wanted,
            project,
            place,
            found: Arc::clone(&found),
        };
        self.ask_until_begun(Wish::Find(Box::new(finding)), self.taken_within, busy)?;
        let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(std::mem::take(&mut found))
    }

    /// Ждёт, пока окно не начнёт, но не дольше `within`. Дальше начать оно уже не вправе, а отвечает известное препятствие или `late`.
    fn ask_until_begun(
        &self,
        wish: Wish,
        within: Duration,
        late: fn() -> Refusal,
    ) -> Result<(), Refusal> {
        let Asked {
            number,
            answered,
            bond,
            obstacle,
        } = self.put(wish);
        match answered.recv_timeout(within) {
            Ok(done) => done,
            Err(RecvTimeoutError::Timeout) if settle(&bond, Bond::GivenUp) => {
                self.take_back(number);
                // Окно могло успеть подписать, что сейчас начнёт: подпись уйдёт с первым же его кадром.
                self.wake();
                let known = obstacle.lock().unwrap_or_else(PoisonError::into_inner);
                Err(known.clone().unwrap_or_else(late))
            }
            // Начало в последний миг: чем кончилось, теперь дождутся.
            Err(RecvTimeoutError::Timeout) => answered.recv().unwrap_or_else(|_| Err(busy())),
            Err(RecvTimeoutError::Disconnected) => Err(busy()),
        }
    }

    fn ask(&self, wish: Wish) -> Result<(), Refusal> {
        let Asked {
            number, answered, ..
        } = self.put(wish);
        match answered.recv_timeout(self.taken_within) {
            Ok(done) => done,
            Err(RecvTimeoutError::Timeout) if self.take_back(number).is_some() => Err(busy()),
            // За просьбу взялись: чем она кончится, теперь дождутся.
            Err(RecvTimeoutError::Timeout) => answered.recv().unwrap_or_else(|_| Err(busy())),
            Err(RecvTimeoutError::Disconnected) => Err(busy()),
        }
    }
}

fn busy() -> Refusal {
    Refusal::new(RefusalCode::Busy).because(reasons::WINDOW_BUSY)
}

impl ReplacesProject for Errands {
    fn replace(&self, next: Next, leaving: Leaving) -> Result<(), Refusal> {
        self.ask(Wish::Project { next, leaving })
    }
}
