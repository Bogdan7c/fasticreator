//! Мир меняется посреди работы (правила 1 и 4 раздела «Five mistakes we do not repeat» в `AGENTS.md`).
//!
//! Проверка одна на все службы реестра. Работу каждой держат в двух местах ([`Moment`]): когда за неё взялись, но считать не начали, и когда всё посчитано, но ещё не сдано. Пока она стоит, случается
//! одна перемена ([`Change`]), и просит об этом то чужая программа, то окно, которое своё повторяет само. Потом работу отпускают и требуют одного и того же, чьей бы она ни была:
//!
//! - кончилась за срок, и исход назван;
//! - то, что человек решил позже просьбы, цело, а соседние ветки и другой проект не тронуты;
//! - «готово» — значит, сделано и всё остальное: уступить руке и молча бросить заказ нельзя ([`rest`](super::proof::rest));
//! - запись в истории одна или ни одной, и одна отмена возвращает всё как было;
//! - не принятая работа не оставила ни файла, ни черновика;
//! - ни одну работу не исполнили дважды.
//!
//! Новая служба встаёт сюда сама, вместе со строкой в реестре. Чем её работу можно испортить, она говорит в своём стенде ([`midst`](super::proof::midst)), а промолчать не может: проверка красная. Перемена, которая к
//! службе не относится, названа вместе с причиной: [`Change::spares`].
mod verdict;
mod world;

use super::*;
use crate::session::works::proof::{
    Trial,
    halted::Moment,
    midst::{Facts, Files, is_same_place},
    rest::undone,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use world::World;

/// Что случается посреди работы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// Рукой поправили ровно то, что работа заменит.
    ByHand,
    /// Рядом поправили постороннее.
    Beside,
    /// Ctrl+Z: отменили последнюю правку.
    Undone,
    /// Человек ушёл в другую ветку и правит там.
    Variant,
    /// Открыли другой проект.
    Project,
    /// На месте файла, который служба читает, лежит уже другой.
    Swapped,
    /// Файл убрали.
    Removed,
    /// Незаконченную запись положили на монтаж: теперь её держит открытый проект.
    Held,
    /// Право отозвали.
    Right,
    /// Передумали.
    Stopped,
    /// Правят чаще, чем успевает повтор. Просьба окна при этом в силе и кончается, когда править перестали, а просьба программы — сразу.
    Restless,
    /// То же, и посреди правок просьбу снимают.
    RestlessGivenUp,
}

/// Кто просит.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asker {
    /// Чужая программа: её просьба — одна работа, и `outdated` для неё ответ.
    Program,
    /// Окно: его просьба остаётся в силе и повторяется сама.
    Window,
}

/// Служба и всё, что о ней уже выяснили.
struct Subject {
    capability: protocol::Capability,
    about: About,
    facts: Facts,
}

impl Subject {
    fn of(service: &dyn Service) -> Self {
        Self {
            capability: service.capability(),
            about: service.about(),
            facts: service.facts(),
        }
    }

    /// Ещё одна такая же служба. У каждого случая своя: занятое одной работой помнит сама служба, и два мира делили бы его.
    fn served(&self) -> Served {
        let mut all = services::all().into_iter();
        let own = all.find(|served| served.own.capability().id == self.capability.id);
        own.expect("служба только что была в реестре")
    }

    fn is_about_project(&self) -> bool {
        self.about == About::Project
    }
}

impl Change {
    /// Почему эта перемена к службе не относится. `None` — относится, и её проверяют.
    fn spares(self, own: &Subject, trial: &Trial) -> Option<String> {
        let (Trial::On(stage) | Trial::Beside(stage)) = trial else {
            unreachable!("подставы в реестре нет");
        };
        match self {
            // Правит она монтаж молча — упала бы сама проверка сказанного.
            Self::ByHand if stage.midst.by_hand.is_empty() => Some(match stage.midst.only_adds {
                Some(why) => format!("итог только прибавляет: {why}"),
                None => "ничего из лежавшего в монтаже она не переписывает".to_owned(),
            }),
            Self::Swapped | Self::Removed => match &stage.midst.files {
                Some(Files::None(why)) => Some(format!("файлов человека не читает: {why}")),
                _ => None,
            },
            Self::Held => {
                let is_asked = own.about == About::BesideOpen;
                (!is_asked)
                    .then(|| "с файлами, которые мог взять проект, она дела не имеет".to_owned())
            }
            Self::RestlessGivenUp => {
                let is_repeated = own.is_about_project();
                (!is_repeated).then(|| "она не о проекте, и окно её не повторяет".to_owned())
            }
            Self::Right => {
                let is_free = own.capability.rights.is_empty();
                is_free.then(|| "прав для неё не нужно".to_owned())
            }
            _ => None,
        }
    }

    /// Сколько у неё случаев: рукой решают по одному, иначе первое же решение заслонило бы остальные.
    fn cases(self, trial: &Trial) -> usize {
        match (self, trial) {
            (Self::ByHand, Trial::On(stage) | Trial::Beside(stage)) => stage.midst.by_hand.len(),
            _ => 1,
        }
    }

    /// Правят ли ещё и после того, как работу отпустили.
    fn is_restless(self) -> bool {
        matches!(self, Self::Restless | Self::RestlessGivenUp)
    }

    /// Кому такое случается увидеть.
    fn askers(self, own: &Subject) -> Vec<Asker> {
        let both = vec![Asker::Program, Asker::Window];
        match self {
            // Права отзывают у программы: у окна их не отнять.
            Self::Right => vec![Asker::Program],
            // Остаётся в силе и повторяется только просьба окна.
            Self::RestlessGivenUp => vec![Asker::Window],
            // Повторять нечего, пока вход не сменить: такая просьба для окна та же самая.
            _ if !own.is_about_project() => vec![Asker::Program],
            _ => both,
        }
    }
}

/// Проверяет одну перемену у всех служб. Упавшие не мешают остальным: в сообщении все сразу.
fn survives(change: Change) {
    let mut wrong = Vec::new();
    let (mut services_tried, mut tried) = (0, 0);
    for served in services::all() {
        let own = Subject::of(&*served.own);
        let id = own.capability.id.as_str();
        let trial = served.own.trial();
        if let Some(why) = change.spares(&own, &trial) {
            println!("{change:?}: {id} — не относится: {why}");
            continue;
        }
        let mut cases = Vec::new();
        for case in 0..change.cases(&trial) {
            for asker in change.askers(&own) {
                cases.extend([Moment::Begun, Moment::Ready].map(|moment| (case, asker, moment)));
            }
        }
        services_tried += 1;
        tried += cases.len();
        // Мир у каждого случая свой, и ждать друг друга им незачем.
        let failed = std::thread::scope(|scope| {
            let own = &own;
            let running = cases.into_iter().map(|(case, asker, moment)| {
                let run = move || World::of(own, moment, asker).meets(change, case);
                let name = format!("{id}, {asker:?}, {moment:?}, случай {case}");
                (name, scope.spawn(run))
            });
            let running: Vec<_> = running.collect();
            let ended = running.into_iter();
            let ended = ended.map(|(name, run)| (name, run.join()));
            let failed = ended.filter_map(|(name, end)| Some((name, end.err()?)));
            failed.collect::<Vec<_>>()
        });
        wrong.extend(
            failed
                .iter()
                .map(|(name, why)| format!("{name}: {}", words(&**why))),
        );
    }
    println!("{change:?}: служб {services_tried}, случаев {tried}");
    assert!(tried > 0, "{change:?}: проверять не на ком");
    let all = wrong.len();
    let wrong = wrong.join("\n\n");
    assert!(all == 0, "{change:?}: {all} из {tried}\n\n{wrong}");
}

/// Что сказала упавшая проверка.
fn words(why: &(dyn std::any::Any + Send)) -> String {
    let fixed = why.downcast_ref::<&str>().map(|own| (*own).to_owned());
    let own = why.downcast_ref::<String>().cloned().or(fixed);
    own.unwrap_or_else(|| "упало без слов".to_owned())
}

/// Что о службах говорит их же монтаж: на всё ли, что переписывает итог, в проверке есть решение рукой, и правду ли службы сказали о себе.
#[test]
fn every_service_says_how_a_hand_decides_the_same() {
    let mut wrong = Vec::new();
    for service in all() {
        let id = service.capability().id;
        match catch_unwind(AssertUnwindSafe(|| service.facts())) {
            Ok(facts) => println!(
                "{id}: переписывает {:?}, повтор {}",
                facts.rewritten,
                if facts.nudge.is_some() {
                    "бывает"
                } else {
                    "не нужен"
                }
            ),
            Err(why) => wrong.push(words(&*why)),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n\n"));
}

#[test]
fn a_newer_edit_of_the_same_thing_wins() {
    survives(Change::ByHand);
}

#[test]
fn an_edit_beside_is_kept_and_does_no_harm() {
    survives(Change::Beside);
}

#[test]
fn what_was_undone_does_not_come_back() {
    survives(Change::Undone);
}

#[test]
fn another_variant_is_left_alone() {
    survives(Change::Variant);
}

#[test]
fn another_project_is_left_alone() {
    survives(Change::Project);
}

#[test]
fn a_swapped_file_stays_as_it_was_put() {
    survives(Change::Swapped);
}

#[test]
fn a_removed_file_does_not_hang_the_work() {
    survives(Change::Removed);
}

#[test]
fn a_file_the_project_has_taken_is_not_touched() {
    survives(Change::Held);
}

#[test]
fn a_right_taken_back_ends_the_work() {
    survives(Change::Right);
}

#[test]
fn a_stopped_work_leaves_nothing() {
    survives(Change::Stopped);
}

#[test]
fn edits_without_a_pause_only_put_the_work_off() {
    survives(Change::Restless);
}

#[test]
fn a_repeated_work_can_be_stopped_at_any_moment() {
    survives(Change::RestlessGivenUp);
}
