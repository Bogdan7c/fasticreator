//! Начало ветки, когда приёмов было несколько, а отменяют не последний: уходит только то, что принёс отменённый, и ничего из принятого
//! после него. Пропади оно из начала — и новая работа ветки выглядела бы прежней: её не предложили бы, а свежее из главной затёрло бы её.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    Dice,
    branch::{everything_of, only, property},
    desk::{Client, Desk, MAIN, clips, fade, film, mark, settings, turn},
};
use document::model::ids::ClipId;
use protocol::*;
use serde_json::{Value, json};
use std::{collections::BTreeMap, num::NonZeroUsize};

const OPACITY: &str = "look.opacity";
const ROTATION: &str = "look.rotation";

/// Сколько раз пробовать, если не сказано иначе: `FASTICREATOR_RANDOM_EDITS=300`.
const USUAL_RUNS: u64 = 40;
/// Прогулка, на которой забытые приёмы увели значение и вернули, а сняли потом тот, что стоял перед ними.
const THERE_AND_BACK: [u64; 1] = [558];
/// Сколько дел за прогулку.
const ROUNDS: usize = 24;

/// Чем ветка и главная отличаются. Сделанное обеими одинаково сюда не входит.
fn offered(client: &Client, made: VariantId) -> Vec<(Side, String)> {
    let found = client.compare(made).into_iter();
    found
        .filter(|one| one.side != Side::Same)
        .map(|one| (one.side, one.unit.part.unwrap_or_default()))
        .collect()
}

fn rotation(client: &Client, variant: VariantId, clip: &str) -> Value {
    client.look_in(variant, clip)["rotation"].clone()
}

/// Обе стороны поставили 70 %, и первый приём принёс одну метку, а одинаковое стало общим. Второй принёс 50 % и поворот. Потом ветка
/// вернула поворот. Отменили первый приём: поворот ветки по-прежнему её новая работа, и свежее из главной её не затирает.
#[test]
fn an_earlier_acceptance_undone_leaves_the_later_one_whole() {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clip = clips(&desk.document()).remove(0);
    let made = ann.branch("bright");
    window.send("same", vec![fade(&clip, 70.0)]).unwrap();
    let work = vec![fade(&clip, 70.0), mark(1.0)];
    ann.send_in(made, "first", work).unwrap();
    let first = window.accept("one", &everything_of(made)).unwrap();
    let more = vec![fade(&clip, 50.0), turn(&clip, 15.0)];
    ann.send_in(made, "second", more).unwrap();
    window.accept("two", &everything_of(made)).unwrap();
    ann.send_in(made, "back", vec![turn(&clip, 0.0)]).unwrap();
    let before = [(Side::Theirs, ROTATION.to_owned())];
    assert_eq!(offered(&ann, made), before);

    let edit = (MAIN, first.receipt.revision);
    window.revert("no", edit, Reach::ThisEdit).unwrap();
    assert_eq!(window.opacity(&clip), 50.0, "второй приём стоит");
    let found = offered(&ann, made);
    assert!(found.contains(&before[0]), "{found:?}");
    assert!(
        !found.iter().any(|(_, part)| part == OPACITY),
        "яркость у обеих одна: {found:?}"
    );
    // Свежее из главной поворота ветки не затирает, а принятое возвращает поворот и туда.
    window.send("own", vec![mark(9.0)]).unwrap();
    let fresh = AcceptWork {
        into: Some(made),
        ..everything_of(MAIN)
    };
    ann.accept("fresh", &fresh).unwrap();
    assert_eq!(rotation(&ann, made, &clip), json!(0.0));
    window.accept("three", &everything_of(made)).unwrap();
    assert_eq!(rotation(&window, MAIN, &clip), json!(0.0));

    // Владелец передумал: сперва о последнем приёме, потом и об отмене первого. Поворот ветки всё так же ждёт.
    for step in ["undo three", "undo own", "undo no"] {
        window.undo_in(MAIN, step).unwrap();
        assert_eq!(rotation(&window, MAIN, &clip), json!(15.0), "{step}");
    }
    let found = offered(&ann, made);
    assert!(found.contains(&before[0]), "{found:?}");
}

/// То же вперёд: первый приём отменили, тем временем приняли другое и вернули первый. Принесённое им снова общее, и что ветка сделала
/// после, видно как её работа.
#[test]
fn an_earlier_acceptance_returned_is_a_part_of_the_start_again() {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clip = clips(&desk.document()).remove(0);
    let made = ann.branch("bright");
    window.send("same", vec![fade(&clip, 70.0)]).unwrap();
    let work = vec![fade(&clip, 70.0), turn(&clip, 15.0)];
    ann.send_in(made, "first", work).unwrap();
    ann.accept("one", &everything_of(made)).unwrap();
    ann.undo_in(MAIN, "no").unwrap();
    ann.send_in(made, "second", vec![fade(&clip, 50.0)])
        .unwrap();
    window.send("same again", vec![fade(&clip, 50.0)]).unwrap();
    // Метка нужна, чтобы было что принять: яркость у обеих уже одна и становится общей сама.
    ann.send_in(made, "mark", vec![mark(1.0)]).unwrap();
    let marker = window.compare(made).into_iter();
    let marker = marker.map(|one| one.unit);
    let marker = marker.filter(|unit| matches!(unit.object, ObjectId::Marker(_)));
    let marker: Vec<_> = marker.map(Pick::Part).collect();
    window.accept("two", &only(made, marker)).unwrap();
    ann.redo_in(MAIN, "yes").unwrap();
    assert_eq!(rotation(&window, MAIN, &clip), json!(15.0));
    assert_eq!(offered(&ann, made), []);
    ann.send_in(made, "back", vec![turn(&clip, 0.0)]).unwrap();
    let found = offered(&ann, made);
    assert_eq!(found, [(Side::Theirs, ROTATION.to_owned())]);
    let part = property(made, &clip, ROTATION);
    window.accept("three", &only(made, vec![part])).unwrap();
    assert_eq!(rotation(&window, MAIN, &clip), json!(0.0));
}

/// Поздний приём отменили раньше раннего. Ничего своего он в начале не оставил, и ранний уходит из него весь, хотя после них приняли ещё и
/// другое.
#[test]
fn an_undone_acceptance_holds_nothing() {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clip = clips(&desk.document()).remove(0);
    let was = window.opacity(&clip);
    let made = ann.branch("bright");
    let accepted = [20.0, 40.0].map(|opacity| {
        let key = format!("fade {opacity}");
        ann.send_in(made, &key, vec![fade(&clip, opacity)]).unwrap();
        let key = format!("accept {opacity}");
        window.accept(&key, &everything_of(made)).unwrap()
    });
    window.undo_in(MAIN, "not the second").unwrap();
    ann.send_in(made, "turn", vec![turn(&clip, 15.0)]).unwrap();
    let beside = only(made, vec![property(made, &clip, ROTATION)]);
    window.accept("beside", &beside).unwrap();
    let edit = (MAIN, accepted[0].receipt.revision);
    window
        .revert("nor the first", edit, Reach::ThisEdit)
        .unwrap();
    assert_eq!(window.opacity(&clip), was);
    assert_eq!(rotation(&window, MAIN, &clip), json!(15.0));
    assert_eq!(offered(&window, made), [(Side::Theirs, OPACITY.to_owned())]);
    let base = window.compare(made).remove(0).base.unwrap();
    assert_eq!(base[OPACITY], json!(was));
}

/// Отменили последний приём, потом первый, а средний стоит. Обратный ход третьего — не чья-то поздняя работа: в начале снова то, что было до
/// всех троих, и вернувшаяся к первому значению ветка предлагает его как новое.
#[test]
fn acceptances_undone_out_of_order_leave_no_trace() {
    let desk = Desk::new();
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clip = clips(&desk.document()).remove(0);
    let was = window.opacity(&clip);
    let made = ann.branch("bright");
    let work = [fade(&clip, 20.0), mark(1.0), fade(&clip, 40.0)];
    let accepted: Vec<_> = work
        .into_iter()
        .enumerate()
        .map(|(at, change)| {
            ann.send_in(made, &format!("work {at}"), vec![change])
                .unwrap();
            let key = format!("accept {at}");
            let done = window.accept(&key, &everything_of(made)).unwrap();
            (MAIN, done.receipt.revision)
        })
        .collect();
    for at in [2, 0] {
        let key = format!("revert {at}");
        window.revert(&key, accepted[at], Reach::ThisEdit).unwrap();
    }
    assert_eq!(window.opacity(&clip), was);
    ann.send_in(made, "again", vec![fade(&clip, 20.0)]).unwrap();
    let mut found = window.compare(made).into_iter();
    let found = found.find(|one| one.unit.part.as_deref() == Some(OPACITY));
    let base = found.unwrap().base.unwrap();
    assert_eq!(base[OPACITY], json!(was));
}

/// Историю чистят у каждого автора свою, поэтому забыть могут поздние приёмы, а ранний ещё можно снять. Поздние дважды поменяли одно и то же
/// и вернули как было: они всё равно были, и с ранним их работа не уходит.
#[test]
fn forgotten_acceptances_outlive_the_one_undone_before_them() {
    let desk = remembering(3);
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clip = clips(&desk.document()).remove(0);
    let made = ann.branch("bright");
    // Одно и то же поставили обе стороны, и с первым приёмом это стало общим.
    window.send("main's", vec![fade(&clip, 70.0)]).unwrap();
    let work = vec![fade(&clip, 70.0), mark(1.0)];
    ann.send_in(made, "branch's", work).unwrap();
    window.accept("first", &everything_of(made)).unwrap();
    for (key, value) in [("second", 50.0), ("third", 70.0)] {
        ann.send_in(made, &format!("{key} work"), vec![fade(&clip, value)])
            .unwrap();
        ann.accept(key, &everything_of(made)).unwrap();
    }
    for at in 0..3 {
        let own = vec![mark(10.0 + f64::from(at))];
        ann.send(&format!("own {at}"), own).unwrap();
        desk.host.tick();
    }
    let known = ann.past(MAIN).into_iter().filter(|edit| edit.is_yours);
    let mut known = known.filter_map(|edit| edit.operation);
    assert!(!known.any(|own| ["second", "third"].contains(&own.as_str())));
    window.undo_in(MAIN, "changed my mind").unwrap();
    assert_eq!(look_of_the_start(&desk, &clip).0, 70.0);
}

/// Прозрачность и поворот клипа в начале ветки.
fn look_of_the_start(desk: &Desk, clip: &str) -> (f32, f32) {
    let (whole, _) = desk.host.work();
    let ObjectId::Clip(id) = clip.parse().unwrap() else {
        panic!("это клип");
    };
    let base = &whole.variants.list[0].base;
    let style = base.clip(ClipId::from_value(id)).unwrap().style();
    (style.opacity, style.rotation)
}

/// Пока отмену считали, история забыла другой приём той же ветки: он ушёл в корень. Отменённый снимается всё равно, а забытый остаётся.
#[test]
fn a_step_forgotten_while_another_is_undone_changes_nothing() {
    let desk = remembering(3);
    let (ann, window) = (desk.editor("ann"), desk.owner());
    let clip = clips(&desk.document()).remove(0);
    let made = ann.branch("bright");
    let was = look_of_the_start(&desk, &clip).0;
    window.send("fresh", vec![turn(&clip, 15.0)]).unwrap();
    let refresh = AcceptWork {
        into: Some(made),
        ..everything_of(MAIN)
    };
    window.accept("refresh", &refresh).unwrap();
    ann.send_in(made, "work", vec![fade(&clip, 40.0)]).unwrap();
    let accepted = ann.accept("accept", &everything_of(made)).unwrap();
    let seen = accepted.receipt.revision;
    assert_eq!(look_of_the_start(&desk, &clip), (40.0, 15.0));
    std::thread::scope(|threads| {
        let (clock, client) = (desk.clock.clone(), ann.clone());
        let running = threads.spawn(move || {
            // Отмену уже посчитали, осталось выпустить.
            clock.stop_me_before_entry(2);
            client.undo("undo", seen)
        });
        let stopped = desk.clock.wait_until_stopped();
        for at in 0..3 {
            let own = vec![mark(10.0 + f64::from(at))];
            window.send_in(made, &format!("own {at}"), own).unwrap();
        }
        desk.host.tick();
        let mut known = window.past(made).into_iter();
        assert!(!known.any(|edit| edit.from_variant.is_some()), "забыли");
        drop(stopped);
        running.join().unwrap().unwrap();
    });
    assert_eq!(look_of_the_start(&desk, &clip), (was, 15.0));
}

/// Сессия, которая помнит столько состояний у каждого автора.
fn remembering(states: usize) -> Desk {
    let mut settings = settings();
    settings.history.states = NonZeroUsize::new(states).unwrap();
    Desk::on(film(), settings, |ports| ports)
}

/// Яркость и поворот клипов, которые правят обе стороны.
type Knobs = BTreeMap<(String, &'static str), Value>;

/// Один приём, как его помнит модель: что было общим до него и что стало.
struct Taken {
    before: Knobs,
    after: Knobs,
    is_standing: bool,
}

/// Чем должно быть начало: исходное и по порядку всё, что поменяли приёмы, которые сейчас в силе. Отменённого приёма для него просто нет.
struct Model {
    start: Knobs,
    taken: Vec<Taken>,
    /// Какая правка истории снимает и возвращает какие приёмы: по версии, которой она вышла в последний раз.
    levers: BTreeMap<(VariantId, Revision), Vec<usize>>,
}

impl Model {
    fn base(&self) -> Knobs {
        let mut base = self.start.clone();
        for step in self.taken.iter().filter(|step| step.is_standing) {
            let changed = step.after.iter();
            let changed = changed.filter(|(knob, value)| step.before[knob] != **value);
            base.extend(changed.map(|(knob, value)| (knob.clone(), value.clone())));
        }
        base
    }

    /// Правки, вышедшие версиями `former`, обратили, и теперь за всё это отвечает одна, вышедшая версией `released`.
    fn turn(&mut self, variant: VariantId, former: &[Revision], released: Revision) {
        let mut held = Vec::new();
        for revision in former {
            held.extend(
                self.levers
                    .remove(&(variant, *revision))
                    .unwrap_or_default(),
            );
        }
        for at in &held {
            self.taken[*at].is_standing ^= true;
        }
        self.levers
            .entry((variant, released))
            .or_default()
            .extend(held);
    }
}

struct Walk {
    desk: Desk,
    people: [Client; 2],
    clips: Vec<String>,
    made: VariantId,
    /// Тот из двоих, кто почти всё время молчит.
    quiet: Option<usize>,
    dice: Dice,
    keys: u64,
    model: Model,
    told: String,
}

/// Сколько раз чего вышло: прогулка без отмен ничего не проверила бы.
#[derive(Debug, Default)]
struct Tally {
    accepted: u64,
    reverted: u64,
    stepped: u64,
    /// Приёмов стояло несколько, а сняли не последний.
    out_of_order: u64,
}

impl Walk {
    fn new(run: u64) -> Self {
        // Помнят от двух состояний до пяти: приёмы то и дело забывают, и снять их уже нельзя, а начало обязано помнить. У каждой пятой
        // прогулки память обычная.
        let desk = match run % 5 {
            4 => Desk::new(),
            short => remembering(2 + short as usize),
        };
        let (ann, window) = (desk.editor("ann"), desk.owner());
        let clips = clips(&desk.document());
        let made = ann.branch("bright");
        let mut walk = Self {
            desk,
            people: [window, ann],
            clips: clips.into_iter().take(2).collect(),
            made,
            quiet: [None, Some(0), Some(1)][run as usize / 5 % 3],
            dice: Dice::new(run + 1),
            keys: 0,
            model: Model {
                start: Knobs::new(),
                taken: Vec::new(),
                levers: BTreeMap::new(),
            },
            told: String::new(),
        };
        walk.model.start = walk.base();
        walk
    }

    fn key(&mut self) -> String {
        self.keys += 1;
        format!("key {}", self.keys)
    }

    fn roll(&mut self, sides: usize) -> usize {
        usize::try_from(self.dice.below(sides as u64)).unwrap()
    }

    /// Кто за это берётся. Тихий почти ничего не делает: его приёмы помнят, когда поздние приёмы другого уже забыты.
    fn person(&mut self) -> usize {
        let is_usual = self.roll(8) != 0;
        match self.quiet.filter(|_| is_usual) {
            Some(quiet) => 1 - quiet,
            None => self.roll(2),
        }
    }

    fn side(&mut self) -> VariantId {
        [MAIN, self.made][self.roll(2)]
    }

    /// Значений мало нарочно: стороны часто ставят одно и то же и часто возвращают прежнее.
    fn edit(&mut self) {
        let at = self.roll(self.clips.len());
        let clip = self.clips[at].clone();
        let value = [0.0, 20.0, 40.0][self.roll(3)];
        let change = match self.roll(2) {
            0 => fade(&clip, value),
            _ => turn(&clip, value),
        };
        let (who, side, key) = (self.person(), self.side(), self.key());
        self.people[who].send_in(side, &key, vec![change]).unwrap();
    }

    /// Начало ветки, каким оно ляжет в файл.
    fn base(&self) -> Knobs {
        let (whole, _) = self.desk.host.work();
        let base = &whole.variants.list[0].base;
        let knobs = self.clips.iter().flat_map(|name| {
            let ObjectId::Clip(id) = name.parse().unwrap() else {
                panic!("это клип");
            };
            let clip = base.clip(ClipId::from_value(id)).unwrap();
            let style = clip.style();
            let named = |part, value: f32| ((name.clone(), part), json!(value));
            [
                named(OPACITY, style.opacity),
                named(ROTATION, style.rotation),
            ]
        });
        knobs.collect()
    }

    /// Принимает работу вверх или свежее вниз. Споры решают в пользу принимаемого.
    fn accept(&mut self) -> bool {
        let (who, into) = (self.person(), self.side());
        let up = self.people[who].settling(self.made);
        let work = if into == MAIN {
            up
        } else {
            AcceptWork {
                from: MAIN,
                into: Some(into),
                at: up.into_at.expect("споры решают о виденном"),
                into_at: Some(up.at),
                ..up
            }
        };
        // Спор в главной решает только владелец, а в своей ветке — и тот, кто её завёл.
        let is_settled = into == MAIN && !work.prevails.is_empty();
        let who = if is_settled { 0 } else { who };
        let (before, key) = (self.base(), self.key());
        let Ok(done) = self.people[who].accept(&key, &work) else {
            return false;
        };
        self.told += &format!("{key}: {who} принял в {into:?}\n");
        self.model.taken.push(Taken {
            before,
            after: self.base(),
            is_standing: true,
        });
        let lever = (into, done.receipt.revision);
        let at = self.model.taken.len() - 1;
        self.model.levers.entry(lever).or_default().push(at);
        true
    }

    /// Шаг по своей истории: какая запись перевернулась, видно по её состоянию до и после.
    fn step(&mut self) -> bool {
        let (who, side, key) = (self.person(), self.side(), self.key());
        let is_back = self.roll(3) != 0;
        let person = &self.people[who];
        let past = person.past(side);
        let done = if is_back {
            person.undo_in(side, &key)
        } else {
            person.redo_in(side, &key)
        };
        let Ok(receipt) = done else {
            return false;
        };
        // Назад — последняя, что стоит. Вперёд — та, которую сняли последней: сняв, ей дали новую версию.
        let own = past.iter().filter(|edit| edit.is_yours);
        let own = own.filter(|edit| edit.is_standing == is_back);
        let turned = [own.map(|edit| edit.revision).max().unwrap()];
        assert!(
            !person
                .past(side)
                .iter()
                .any(|edit| turned[0] == edit.revision)
        );
        self.told += &format!("{key}: {who} шагнул в {side:?}, назад: {is_back}, {turned:?}\n");
        self.model.turn(side, &turned, receipt.revision);
        true
    }

    /// Владелец отменяет правку, чья бы она ни была, одну или с продолжением.
    fn revert(&mut self) -> bool {
        let (side, key) = (self.side(), self.key());
        let past = self.people[0].past(side);
        let standing: Vec<_> = past.iter().filter(|edit| edit.is_standing).collect();
        if standing.is_empty() {
            return false;
        }
        let first = standing[self.roll(standing.len())];
        let reach = [Reach::ThisEdit, Reach::FromHereOn][self.roll(2)];
        let Ok(done) = self.people[0].revert(&key, (side, first.revision), reach) else {
            return false;
        };
        let is_undone = |edit: &&&PastEdit| match reach {
            Reach::ThisEdit => edit.revision == first.revision,
            Reach::FromHereOn => edit.client == first.client && edit.revision >= first.revision,
        };
        let undone = standing.iter().filter(is_undone);
        let undone: Vec<_> = undone.map(|edit| edit.revision).collect();
        // Отменённых владельцем правок в истории больше нет: вернуть их может только он, своим Ctrl+Z.
        let mut left = self.people[0].past(side).into_iter();
        assert!(!left.any(|edit| undone.contains(&edit.revision)));
        self.told += &format!("{key}: отменили {undone:?} в {side:?}\n");
        self.model.turn(side, &undone, done.receipt.revision);
        true
    }

    fn is_out_of_order(&self) -> bool {
        let steps = self.model.taken.iter();
        let mut after_first_gone = steps.skip_while(|step| step.is_standing);
        after_first_gone.any(|step| step.is_standing)
    }
}

/// Какие прогулки делать.
fn runs() -> Vec<u64> {
    let number = |text: &str| -> u64 { text.trim().parse().unwrap() };
    match std::env::var("FASTICREATOR_RANDOM_EDITS") {
        Ok(asked) => match asked.split_once("..") {
            Some((from, to)) => (number(from)..number(to)).collect(),
            None => (0..number(&asked)).collect(),
        },
        Err(_) => (0..USUAL_RUNS).chain(THERE_AND_BACK).collect(),
    }
}

/// Принимают вверх и вниз, отменяют чужое и своё в любом порядке, ходят по истории туда и обратно. Начало всё время ровно такое, какое
/// выходит из исходного и приёмов, которые сейчас в силе.
#[test]
fn the_start_is_made_of_the_acceptances_that_stand() {
    let mut tally = Tally::default();
    for run in runs() {
        let mut walk = Walk::new(run);
        for _ in 0..ROUNDS {
            for _ in 0..=walk.roll(2) {
                walk.edit();
            }
            match walk.roll(5) {
                0..2 => tally.accepted += u64::from(walk.accept()),
                2 => tally.stepped += u64::from(walk.step()),
                _ => tally.reverted += u64::from(walk.revert()),
            }
            tally.out_of_order += u64::from(walk.is_out_of_order());
            let (now, wanted) = (walk.base(), walk.model.base());
            assert_eq!(now, wanted, "прогон {run}\n{}", walk.told);
        }
    }
    if std::env::var_os("FASTICREATOR_RANDOM_EDITS").is_some() {
        println!("{tally:?}");
    }
    for count in [
        tally.accepted,
        tally.stepped,
        tally.reverted,
        tally.out_of_order,
    ] {
        assert!(count > 0, "{tally:?}");
    }
}
