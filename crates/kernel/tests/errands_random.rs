//! Случайные цепочки «выдать, забрать, срок вышел, вернуть, продолжить, выдать результат» против простой модели: после потери
//! права начатое прежде не даёт ни результата, ни порции, и вернувшееся право его не оживляет.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::*;
use kernel::*;
use protocol::*;
use std::time::Duration;

/// Сколько разных цепочек и сколько шагов в каждой. Не настройка: это объём самой проверки.
const CHAINS: u64 = 300;
const STEPS: usize = 80;
/// Больше этого одновременно не начинают: пределы ядра здесь не проверяют.
const OPEN_AT_ONCE: usize = 2;

/// Простой повторяемый генератор: цепочку с бедой можно повторить по её номеру.
struct Dice(u64);

impl Dice {
    fn under(&mut self, bound: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % bound
    }
}

/// Что сейчас выдано программе по модели: ничего или всё, до срока или без него.
#[derive(Clone, Copy)]
enum Given {
    Nothing,
    All { until: Option<u64> },
}

impl Given {
    fn holds(self, second: u64) -> bool {
        match self {
            Self::Nothing => false,
            Self::All { until } => until.is_none_or(|until| second < until),
        }
    }

    fn rights(self) -> Rights {
        let Self::All { until } = self else {
            return Rights::default();
        };
        let all = [Right::Export, Right::ReadFrames];
        let grants = all.map(|right| {
            let mut grant = allow(right);
            grant.scope.until = until.map(|second| START + second);
            grant
        });
        rights(grants.to_vec())
    }
}

/// Начатое дело и то, теряли ли под ним право.
enum Errand {
    Job(JobRun),
    Frame(Reserved),
}

struct Open {
    errand: Errand,
    is_lost: bool,
}

struct World {
    hub: Hub,
    owner: Link,
    program: Link,
    given: Given,
    second: u64,
    open: Vec<Open>,
    /// Сколько дел кончилось так и этак: проверка, в которой одна из сторон не случилась, ничего не проверяет.
    accepted: u32,
    refused: u32,
}

impl World {
    fn new() -> Self {
        let mut hub = hub();
        let owner = join_owner(&mut hub, at(0));
        let given = Given::All { until: None };
        hub.set_rights(owner, &connector("maker"), given.rights(), at(0))
            .unwrap();
        let program = join_again(&mut hub, "maker", at(0));
        Self {
            hub,
            owner,
            program,
            given,
            second: 0,
            open: Vec::new(),
            accepted: 0,
            refused: 0,
        }
    }

    /// Всё начатое, под которым сейчас нет права, потеряло его навсегда.
    fn notice_losses(&mut self) {
        if !self.given.holds(self.second) {
            self.open.iter_mut().for_each(|own| own.is_lost = true);
        }
    }

    fn give(&mut self, given: Given) {
        // Прежние права могли кончиться по сроку ещё до замены, а замена — вернуть.
        self.notice_losses();
        self.given = given;
        let now = at(self.second);
        self.hub
            .set_rights(self.owner, &connector("maker"), given.rights(), now)
            .unwrap();
        self.notice_losses();
    }

    fn begin_job(&mut self) {
        let now = at(self.second);
        let work = JobOrder::new("export.video", Priority::Background);
        let need = Need::new(Right::Export);
        let job = self.hub.order_job(self.program, &need, work, now);
        assert_eq!(job.is_ok(), self.given.holds(self.second), "заказ работы");
        if let Ok(job) = job
            && let Ok(run) = self.hub.start_job(job, now)
        {
            self.keep(Errand::Job(run));
        }
    }

    fn begin_frame(&mut self) {
        let need = Need::new(Right::ReadFrames);
        let reserved = self.hub.reserve(self.program, &need, 10, at(self.second));
        assert_eq!(
            reserved.is_ok(),
            self.given.holds(self.second),
            "кадр: {:?}",
            reserved.as_ref().err()
        );
        if let Ok(reserved) = reserved {
            self.keep(Errand::Frame(reserved));
        }
    }

    fn keep(&mut self, errand: Errand) {
        self.open.push(Open {
            errand,
            is_lost: false,
        });
    }

    /// Дело доходит до результата: он есть ровно тогда, когда права под ним не теряли ни на миг.
    fn end(&mut self, which: usize, chain: u64) {
        self.notice_losses();
        let Open { errand, is_lost } = self.open.swap_remove(which);
        let now = at(self.second);
        let is_given = match errand {
            Errand::Job(run) => {
                let done = Outcome::Done(None);
                let versions = run.versions().clone();
                let settled = self.hub.finish_job(run, done, &versions, now);
                settled == Settled::Accepted
            }
            Errand::Frame(reserved) => {
                let frame = picture(10, Duration::from_secs(1));
                let lent = self.hub.lend_reserved(self.program, reserved, frame, now);
                if let Ok(lease) = &lent {
                    self.hub.release(self.program, lease.id, now).unwrap();
                }
                // Возвращённое занимает место, пока его не заберут.
                let _ = self.hub.take_cleanup();
                lent.is_ok()
            }
        };
        assert_eq!(
            is_given, !is_lost,
            "цепочка {chain}, секунда {}",
            self.second
        );
        match is_given {
            true => self.accepted += 1,
            false => self.refused += 1,
        }
    }

    fn step(&mut self, dice: &mut Dice, chain: u64) {
        match dice.under(8) {
            0 => self.give(Given::All { until: None }),
            1 => {
                let until = self.second + 1 + dice.under(5);
                self.give(Given::All { until: Some(until) });
            }
            2 => self.give(Given::Nothing),
            // Время идёт, а ядро об этом никто не спрашивает: срок оно обязано заметить само.
            3 => self.second += 1 + dice.under(4),
            4 if self.open.len() < OPEN_AT_ONCE => self.begin_job(),
            5 if self.open.len() < OPEN_AT_ONCE => self.begin_frame(),
            _ if !self.open.is_empty() => {
                let which = dice.under(self.open.len() as u64) as usize;
                self.end(which, chain);
            }
            _ => {}
        }
        self.notice_losses();
    }
}

#[test]
fn nothing_begun_before_a_loss_of_a_right_gives_a_result_after_it() {
    let (mut accepted, mut refused) = (0, 0);
    for chain in 0..CHAINS {
        let mut world = World::new();
        let mut dice = Dice(chain);
        for _ in 0..STEPS {
            world.step(&mut dice, chain);
        }
        accepted += world.accepted;
        refused += world.refused;
    }
    assert!(accepted > 100 && refused > 100, "{accepted} {refused}");
}
