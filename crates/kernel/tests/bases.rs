//! Начало ветки, когда приёмов было несколько, а отменяют не последний: уходит только то, что принёс отменённый, и ничего из принятого
//! после него. Пропади оно из начала — и новая работа ветки выглядела бы прежней: её не предложили бы, а свежее из главной затёрло бы её.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod common;

use common::{
    Dice,
    branch::{everything_of, only, property},
    desk::{Client, Desk, MAIN, clips, fade, mark, turn},
};
use document::model::ids::ClipId;
use protocol::*;
use serde_json::{Value, json};
use std::collections::BTreeMap;

const OPACITY: &str = "look.opacity";
const ROTATION: &str = "look.rotation";

/// Сколько раз пробовать, если не сказано иначе: `FASTICREATOR_RANDOM_EDITS=300`.
const USUAL_RUNS: u64 = 40;
/// Сколько раз подряд принимают.
const ROUNDS: usize = 5;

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

/// Яркость и поворот клипов, которые правят обе стороны.
type Knobs = BTreeMap<(String, &'static str), Value>;

struct Rounds {
    desk: Desk,
    ann: Client,
    window: Client,
    clips: Vec<String>,
    made: VariantId,
    dice: Dice,
    keys: u64,
}

impl Rounds {
    fn new(run: u64) -> Self {
        let desk = Desk::new();
        let (ann, window) = (desk.editor("ann"), desk.owner());
        let clips = clips(&desk.document());
        let made = ann.branch("bright");
        Self {
            desk,
            ann,
            window,
            clips: clips.into_iter().take(2).collect(),
            made,
            dice: Dice::new(run + 1),
            keys: 0,
        }
    }

    fn key(&mut self) -> String {
        self.keys += 1;
        format!("key {}", self.keys)
    }

    fn roll(&mut self, sides: u64) -> usize {
        usize::try_from(self.dice.below(sides)).unwrap()
    }

    /// Значений мало нарочно: стороны часто ставят одно и то же и часто возвращают прежнее.
    fn edit(&mut self, variant: VariantId) {
        let at = self.roll(self.clips.len() as u64);
        let clip = self.clips[at].clone();
        let value = [0.0, 20.0, 40.0][self.roll(3)];
        let change = match self.roll(2) {
            0 => fade(&clip, value),
            _ => turn(&clip, value),
        };
        let key = self.key();
        self.ann.send_in(variant, &key, vec![change]).unwrap();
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
}

/// Прогулки, на которых поздний приём увёл значение и вернул к тому, что принёс ранний: по снимкам этого не видно, и ранний забирал его с
/// собой.
const THERE_AND_BACK: [u64; 4] = [1078, 1557, 2005, 2552];

/// Ветку принимали много раз подряд и отменили один из приёмов в середине. Начало помнит всё, что сдвинули приёмы после него, а чего они
/// не трогали, то стоит таким, каким было до отменённого. Передумали — начало снова там, где стояло.
#[test]
fn any_acceptance_undone_takes_back_only_its_own() {
    let number = |text: &str| -> u64 { text.trim().parse().unwrap() };
    let runs: Vec<u64> = match std::env::var("FASTICREATOR_RANDOM_EDITS") {
        Ok(asked) => match asked.split_once("..") {
            Some((from, to)) => (number(from)..number(to)).collect(),
            None => (0..number(&asked)).collect(),
        },
        Err(_) => (0..USUAL_RUNS).chain(THERE_AND_BACK).collect(),
    };
    // Отмены, после которых у начала нашлось и что вернуть, и что оставить.
    let mut mixed = 0;
    for run in runs {
        let mut rounds = Rounds::new(run);
        let mut bases = vec![rounds.base()];
        let mut accepted = Vec::new();
        for _ in 0..ROUNDS {
            for _ in 0..=rounds.roll(3) {
                let made = rounds.made;
                rounds.edit(made);
            }
            if rounds.roll(2) == 0 {
                rounds.edit(MAIN);
            }
            let (key, work) = (rounds.key(), rounds.window.settling(rounds.made));
            let Ok(done) = rounds.window.accept(&key, &work) else {
                continue;
            };
            accepted.push(done.receipt.revision);
            bases.push(rounds.base());
        }
        if accepted.len() < 2 {
            continue;
        }
        let early = rounds.roll(accepted.len() as u64 - 1);
        let stood = rounds.base();
        let (key, edit) = (rounds.key(), (MAIN, accepted[early]));
        if rounds.window.revert(&key, edit, Reach::ThisEdit).is_err() {
            // За неё держится более поздняя правка главной.
            continue;
        }
        let later = |knob| {
            let steps = bases[early + 1..].windows(2);
            steps.into_iter().any(|step| step[0][knob] != step[1][knob])
        };
        let now = rounds.base();
        let (mut kept, mut returned) = (false, false);
        for (knob, value) in &now {
            let own = &bases[early][knob];
            let wanted = if later(knob) { &stood[knob] } else { own };
            assert_eq!(value, wanted, "прогон {run}: {knob:?} из {bases:#?}");
            let is_moved = own != &stood[knob];
            kept |= is_moved && later(knob);
            returned |= is_moved && !later(knob);
        }
        mixed += u64::from(kept && returned);
        let key = rounds.key();
        rounds.window.undo_in(MAIN, &key).unwrap();
        assert_eq!(rounds.base(), stood, "прогон {run}");
    }
    assert!(mixed > 0);
}
