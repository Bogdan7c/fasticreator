//! Случайные цепочки «выдать, забрать, срок вышел, вернуть» над тем, что держится на праве и после ответа программе: разрешение
//! долгого дела (запись голоса, расшифровка и её продолжение), подписка на события и повтор уже отвеченной просьбы. Простая
//! модель: потерянное хоть на миг не оживает, а повтор ничего не начинает заново.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    START, allow,
    desk::{Client, Desk, capability, clips, fade, package},
};
use kernel::*;
use protocol::*;
use serde_json::json;
use std::sync::Arc;

/// Сколько разных цепочек и сколько шагов в каждой. Не настройка: это объём самой проверки.
const CHAINS: u64 = 60;
const STEPS: usize = 60;

const COLLECT: &str = "words.collect";

/// Одно действие, которое заводит работу: по ней берут разрешение долгого дела.
struct Collector;

impl Actions for Collector {
    fn list(&self) -> Vec<Capability> {
        let read = vec![Right::ReadContent];
        vec![capability(COLLECT, CapabilityKind::Job, read)]
    }

    fn perform(&self, _: &Asked, _: &str, _: &Value) -> Result<Acted, Refusal> {
        let order = JobOrder::new(COLLECT, Priority::Background);
        Ok(Acted::Ordered(Box::new(order)))
    }
}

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

/// Разрешение долгого дела и то, теряли ли под ним право.
struct Held {
    warrant: Warrant,
    is_lost: bool,
}

struct World {
    desk: Desk,
    program: Client,
    clip: String,
    /// Что выдано по модели: `None` — ничего, `Some(None)` — всё без срока, `Some(Some(секунда))` — всё до неё.
    given: Option<Option<u64>>,
    second: u64,
    held: Vec<Held>,
    /// Подписка, если она есть, и теряли ли под ней право.
    stream_lost: Option<bool>,
    /// Просьбы, на которые уже ответили согласием: их и повторяют.
    answered: Vec<String>,
    keys: u64,
    /// Сколько раз дожила и не дожила каждая из сторон: проверка, в которой одна не случилась, ничего не проверяет.
    alive: u32,
    dead: u32,
}

impl World {
    fn new() -> Self {
        let desk = Desk::acting(Arc::new(Collector));
        let program = desk.join("ann", Vec::new());
        let clip = clips(&desk.document()).remove(0);
        let mut world = Self {
            desk,
            program,
            clip,
            given: None,
            second: 0,
            held: Vec::new(),
            stream_lost: None,
            answered: Vec::new(),
            keys: 0,
            alive: 0,
            dead: 0,
        };
        world.give(Some(None));
        world
    }

    fn holds(&self) -> bool {
        let Some(until) = self.given else {
            return false;
        };
        until.is_none_or(|until| self.second < until)
    }

    /// Всё начатое, под которым сейчас нет права, потеряло его навсегда.
    fn notice_losses(&mut self) {
        if self.holds() {
            return;
        }
        self.held.iter_mut().for_each(|own| own.is_lost = true);
        if let Some(is_lost) = &mut self.stream_lost {
            *is_lost = true;
        }
    }

    fn give(&mut self, given: Option<Option<u64>>) {
        // Прежние права могли кончиться по сроку ещё до замены, а замена — вернуть.
        self.notice_losses();
        self.given = given;
        let grants = given.map_or_else(Vec::new, |until| {
            let grants = [Right::ReadProject, Right::ReadContent].map(|right| {
                let mut grant = allow(right);
                grant.scope.until = until.map(|second| START + second);
                grant
            });
            grants.to_vec()
        });
        let grants = self.desk.host.signed(grants);
        let connector = common::connector("ann");
        self.desk
            .host
            .set_rights(&connector, common::rights(grants));
        self.notice_losses();
    }

    fn next_key(&mut self) -> String {
        self.keys += 1;
        format!("key-{}", self.keys)
    }

    /// Заказывает работу и берёт её разрешение: так держатся запись голоса и расшифровка.
    fn hold(&mut self, chain: u64) {
        let key = self.next_key();
        let asked = self.program.act(&key, COLLECT, json!({}));
        assert_eq!(asked.is_ok(), self.holds(), "цепочка {chain}: {asked:?}");
        if asked.is_err() {
            return;
        }
        self.answered.push(key);
        let run = self.desk.host.start_next_job(&[COLLECT]).unwrap();
        let warrant = self
            .desk
            .host
            .warrant_of(&run)
            .expect("право только что было");
        self.finish(run);
        self.held.push(Held {
            warrant,
            is_lost: false,
        });
    }

    fn finish(&self, run: JobRun) {
        let versions = run.versions().clone();
        let settled = self
            .desk
            .host
            .finish_job(run, Outcome::Done(None), &versions);
        // Кончить работу здесь ничто не мешает: права под ней на этот миг есть.
        assert_eq!(settled, Settled::Accepted);
    }

    /// Дело всё ещё живо, а служба продолжает его следующей работой ровно тогда, когда права под ним не теряли.
    fn go_on(&mut self, which: usize, chain: u64) {
        let Held { warrant, is_lost } = &self.held[which];
        let second = self.second;
        let lapse = self.desk.host.lapse_of(warrant);
        assert_eq!(
            lapse.is_some(),
            *is_lost,
            "цепочка {chain}, секунда {second}"
        );
        let order = JobOrder::new(COLLECT, Priority::Background);
        let project = self.desk.host.project_turn();
        let next = self
            .desk
            .host
            .order_job_about(project, order, Some(warrant));
        assert_eq!(
            next.is_ok(),
            !*is_lost,
            "продолжение, цепочка {chain}, секунда {second}"
        );
        match next {
            Ok(next) => {
                let run = self.desk.host.start_job(next.id()).unwrap();
                self.finish(run);
                self.alive += 1;
            }
            Err(_) => self.dead += 1,
        }
    }

    fn subscribe(&mut self) {
        let subscribe = Subscribe {
            topics: vec![Topic::Document],
            after: None,
        };
        let heard = self.program.ask(Request::Subscribe(subscribe));
        assert!(
            matches!(heard, ServerMessage::Subscribed { .. }),
            "{heard:?}"
        );
        self.stream_lost = Some(false);
    }

    /// Владелец правит, и подписчик слышит об этом ровно тогда, когда права под подпиской не теряли.
    fn listen(&mut self, chain: u64) {
        let Some(is_lost) = self.stream_lost else {
            return;
        };
        let _ = self.program.news();
        let key = self.next_key();
        let opacity = 1.0 + (self.keys % 90) as f64;
        let change = fade(&self.clip, opacity);
        let edit = package(&key, self.desk.revision(), vec![change]);
        self.desk.owner().edit(edit).unwrap();
        let news = self.program.news();
        let heard = news
            .iter()
            .any(|body| matches!(body, EventBody::Edited { .. }));
        assert_eq!(
            heard, !is_lost,
            "подписка, цепочка {chain}, секунда {}: {news:?}",
            self.second
        );
        match heard {
            true => self.alive += 1,
            false => self.dead += 1,
        }
    }

    /// Та же просьба с тем же ключом ничего не начинает заново, а без права на неё не отвечают вовсе.
    fn repeat(&mut self, which: usize, chain: u64) {
        let key = self.answered[which].clone();
        let asked = self.program.act(&key, COLLECT, json!({}));
        assert_eq!(
            asked.is_ok(),
            self.holds(),
            "повтор, цепочка {chain}: {asked:?}"
        );
        assert!(
            self.desk.host.start_next_job(&[COLLECT]).is_none(),
            "повтор завёл вторую работу, цепочка {chain}"
        );
    }

    fn step(&mut self, dice: &mut Dice, chain: u64) {
        let pick = |dice: &mut Dice, among: usize| dice.under(among as u64) as usize;
        match dice.under(12) {
            0 => self.give(Some(None)),
            1 => {
                let until = self.second + 1 + dice.under(5);
                self.give(Some(Some(until)));
            }
            2 => self.give(None),
            // Время идёт, а ядро об этом никто не спрашивает: срок оно обязано заметить само.
            3 => {
                let passed = 1 + dice.under(4);
                self.second += passed;
                self.desk.clock.pass(passed);
            }
            4 => self.hold(chain),
            5 if self.holds() => self.subscribe(),
            6 | 7 if !self.held.is_empty() => {
                let which = pick(dice, self.held.len());
                self.go_on(which, chain);
            }
            8 | 9 => self.listen(chain),
            _ if !self.answered.is_empty() => {
                let which = pick(dice, self.answered.len());
                self.repeat(which, chain);
            }
            _ => {}
        }
        self.notice_losses();
    }
}

#[test]
fn what_is_held_by_a_right_does_not_come_back_after_losing_it() {
    let (mut alive, mut dead) = (0, 0);
    for chain in 0..CHAINS {
        let mut world = World::new();
        let mut dice = Dice(chain);
        for _ in 0..STEPS {
            world.step(&mut dice, chain);
        }
        alive += world.alive;
        dead += world.dead;
    }
    assert!(alive > 50 && dead > 50, "{alive} {dead}");
}
