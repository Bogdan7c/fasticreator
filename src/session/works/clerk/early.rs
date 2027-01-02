//! Просьбы, которые составлять ещё рано: вход второй известен только по итогу первой.
//!
//! Ждёт за всех один поток, сколько бы их ни накопилось, и живёт он, пока есть кого ждать. Составляет их не он: вход разбирает служба, и зависни она на диске, остальные ждали бы
//! вместе с ней. Поэтому созревшую просьбу он отдаёт обычным потокам [`Scribe`], в том же пределе, что и просьбы окна. Места у них нет — просьба ждёт и его.
//!
//! Чего именно ждать, знает сама просьба ([`When`]): её спрашивают после каждого звонка сессии и не позже срока, который она назвала.
use super::{InHands, Scribe, Terms, Ticket};
use kernel::{Ear, ProjectTurn, reasons};
use protocol::{Action, Refusal, RefusalCode};
use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

/// Сколько спать, когда будит только звонок.
pub(super) const UNTIL_A_RING: Duration = Duration::from_secs(3_600);

/// Пора ли составлять.
pub(super) enum Ripeness {
    /// Рано. Спросить снова после звонка, но не позже, чем пройдёт столько.
    NotYet(Duration),
    Ripe(Action),
    /// Просить не о чем, и это не беда.
    NotNeeded,
    Never(Refusal),
}

/// Спрашивают в потоке ожидания, вне замков. Ни диска, ни долгого счёта здесь быть не должно: за этой просьбой стоят остальные.
pub(super) type When = Box<dyn FnMut(&Scribe) -> Ripeness + Send>;

/// Просьба, которой ещё рано.
pub(super) struct Early {
    in_hands: InHands,
    /// Для какого проекта просили: номера в просьбе — его.
    project: ProjectTurn,
    when: When,
    /// Уже созрела, но составить пока некому.
    ripe: Option<Action>,
    /// По итогу какой её составят.
    former: Option<Ticket>,
}

impl Early {
    pub fn new(in_hands: InHands, project: ProjectTurn, when: When) -> Self {
        Self {
            in_hands,
            project,
            when,
            ripe: None,
            former: None,
        }
    }

    /// Это продолжение той просьбы: о ней помнят, пока не составят эту.
    pub fn following(self, former: Ticket) -> Self {
        let former = Some(former);
        Self { former, ..self }
    }

    /// Спрашивает, пора ли. `None` — ждать её больше не надо, и чем кончилось, знает билет. Иначе она сама и сколько можно спать.
    fn look(
        mut self,
        scribe: &Scribe,
        open: &Result<ProjectTurn, Refusal>,
    ) -> Option<(Self, Duration)> {
        if self.in_hands.is_recalled() {
            self.in_hands.give_up();
            return None;
        }
        let is_here = match open {
            Ok(open) if *open == self.project => Ok(()),
            Ok(_) => Err(Refusal::new(RefusalCode::Conflict).because(reasons::PROJECT_REPLACED)),
            Err(closed) => Err(closed.clone()),
        };
        if let Err(refusal) = is_here {
            self.in_hands.end(Err(refusal));
            return None;
        }
        let ripeness = match self.ripe.take() {
            Some(action) => Ripeness::Ripe(action),
            None => (self.when)(scribe),
        };
        match ripeness {
            Ripeness::NotYet(sleep) => Some((self, sleep)),
            Ripeness::Ripe(action) => match scribe.seat() {
                Some(seat) => {
                    let terms = Terms {
                        former: self.former,
                        ..Terms::default()
                    };
                    scribe.compose(self.in_hands.seated(seat), action, terms);
                    None
                }
                // Освободившееся место звонит само.
                None => {
                    self.ripe = Some(action);
                    Some((self, UNTIL_A_RING))
                }
            },
            Ripeness::NotNeeded => {
                self.in_hands.give_up();
                None
            }
            Ripeness::Never(refusal) => {
                self.in_hands.end(Err(refusal));
                None
            }
        }
    }
}

/// Просьбы, о которых поток ожидания ещё не знает, и есть ли он сам.
#[derive(Default)]
struct Inbox {
    new: Vec<Early>,
    has_thread: bool,
    /// Заказчика больше нет: ждать не для кого.
    is_closed: bool,
    #[cfg(test)]
    started: usize,
}

struct Shared {
    scribe: Scribe,
    inbox: Mutex<Inbox>,
}

impl Shared {
    fn inbox(&self) -> MutexGuard<'_, Inbox> {
        // Под замком только список и два признака: паника соседа их не портит.
        self.inbox.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ждёт за всех. Возвращается, когда ждать больше некого.
    fn watch(&self, mut ear: Ear) {
        let mut waiting: Vec<Early> = Vec::new();
        loop {
            {
                let mut inbox = self.inbox();
                waiting.append(&mut inbox.new);
                if waiting.is_empty() || inbox.is_closed {
                    // Под тем же замком, под которым видно, что никого нет: следующая просьба заведёт поток заново.
                    inbox.has_thread = false;
                    break;
                }
            }
            let view = self.scribe.session.view(self.scribe.link);
            let open = view.map(|view| view.project);
            let mut sleep = UNTIL_A_RING;
            waiting = waiting
                .into_iter()
                .filter_map(|early| {
                    let (early, at_most) = early.look(&self.scribe, &open)?;
                    sleep = sleep.min(at_most);
                    Some(early)
                })
                .collect();
            ear.wait_for_news(sleep);
        }
        let closing = Refusal::new(RefusalCode::Unavailable).because(reasons::SESSION_CLOSING);
        for early in waiting {
            early.in_hands.end(Err(closing.clone()));
        }
    }
}

/// Поток ожидания упал. Его просьбы кончились отказом сами, вместе с ним; здесь — те, о которых он узнать не успел.
struct Fallen<'a>(&'a Shared);

impl Drop for Fallen<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let left = {
                let mut inbox = self.0.inbox();
                inbox.has_thread = false;
                std::mem::take(&mut inbox.new)
            };
            drop(left);
        }
    }
}

/// Где ждут просьбы одного заказчика. Не стало заказчика — отпускают всех.
pub(super) struct WaitingRoom(Arc<Shared>);

impl WaitingRoom {
    pub fn new(scribe: Scribe) -> Self {
        Self(Arc::new(Shared {
            scribe,
            inbox: Mutex::default(),
        }))
    }

    /// Дальше за просьбой смотрят здесь. Не ждёт.
    pub fn take(&self, early: Early) {
        let shared = &self.0;
        let mut inbox = shared.inbox();
        inbox.new.push(early);
        if inbox.has_thread {
            drop(inbox);
            shared.scribe.told.wake();
            return;
        }
        // Ухо заводят раньше, чем поток впервые спросит: звонок между ними не пропадёт.
        let started = shared.scribe.session.ear(shared.scribe.link);
        let started = started.and_then(|ear| {
            let own = Arc::clone(shared);
            let thread = std::thread::Builder::new().name("works-early".to_owned());
            let thread = thread.spawn(move || {
                let _fallen = Fallen(&own);
                own.watch(ear);
            });
            thread.map(drop).map_err(|error| {
                eprintln!("За просьбами некому присмотреть: {error}");
                Refusal::new(RefusalCode::Failed)
            })
        });
        let Err(refusal) = started else {
            inbox.has_thread = true;
            #[cfg(test)]
            {
                inbox.started += 1;
            }
            return;
        };
        let left = std::mem::take(&mut inbox.new);
        drop(inbox);
        for early in left {
            early.in_hands.end(Err(refusal.clone()));
        }
    }

    /// Сколько раз его заводили и есть ли он сейчас. Без дела его быть не должно.
    #[cfg(test)]
    pub fn threads(&self) -> (usize, bool) {
        let inbox = self.0.inbox();
        (inbox.started, inbox.has_thread)
    }
}

impl Drop for WaitingRoom {
    fn drop(&mut self) {
        self.0.inbox().is_closed = true;
        self.0.scribe.told.wake();
    }
}
