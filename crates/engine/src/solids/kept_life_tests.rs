//! Случайная жизнь показа рядом с файлами физики: их пишут, портят, обрезают и теряют, а монтаж правят и открывают заново. Что бы ни случилось, кадр приходит, и он тот же, что без всяких файлов.
#![allow(clippy::unwrap_used)]
use super::{
    KeptShelf,
    kept_tests::{Desk, Folder, answers, drawn, ended, letter},
};
use crate::{
    model::{physics::PhysicsKnob as Knob, project::Project},
    plan::PlaybackPlan,
    test_support::DirectEdits as _,
};
use std::{collections::HashMap, fs, ops::Range, sync::Arc};

/// Сколько последовательностей в обычном прогоне и сколько в каждой шагов.
const USUAL: Range<u64> = 0..3;
const STEPS: usize = 24;
/// `FASTICREATOR_RANDOM_KEPT=<от>..<до>`: больше или одну упавшую.
const ASKED_BY: &str = "FASTICREATOR_RANDOM_KEPT";
/// Куда смотрят: начало, полёт, удар и покой.
const MOMENTS: [f64; 5] = [0.0, 0.3, 1.1, 2.4, 5.7];
const BOUNCES: [f32; 3] = [0.0, 40.0, 80.0];

struct Dice(u64);

impl Dice {
    const fn below(&mut self, most: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 33) as usize) % most
    }
}

/// Буква с такой упругостью: один и тот же клип в любом из падений.
fn film(bounce: usize) -> Project {
    let mut film = letter("o");
    let clip = film.clips_everywhere().next().unwrap().id();
    let values = [(Knob::Bounce.id(), BOUNCES[bounce].into())];
    film.set_physics_values(clip, &values.into()).unwrap();
    film
}

struct Life<'a> {
    folder: &'a Folder,
    desk: Desk,
    plan: PlaybackPlan,
    bounce: usize,
    /// Каким кадр выходит без файлов.
    known: &'a mut HashMap<(usize, usize), Vec<u8>>,
    story: Vec<String>,
}

impl<'a> Life<'a> {
    fn new(folder: &'a Folder, known: &'a mut HashMap<(usize, usize), Vec<u8>>) -> Self {
        let desk = Desk::open(&film(0), folder);
        Self {
            plan: desk.plan(),
            desk,
            folder,
            bounce: 0,
            known,
            story: Vec::new(),
        }
    }

    fn looks(&mut self, at: usize) {
        let wanted = self.known.entry((self.bounce, at)).or_insert_with(|| {
            let alone = Folder::new("life-alone");
            Desk::open(&film(self.bounce), &alone).frame(MOMENTS[at])
        });
        let plan = self.plan.clone();
        let shown = answers(move || drawn(&plan, MOMENTS[at]));
        assert!(shown == *wanted, "кадр не тот: {:#?}", self.story);
    }

    /// Правка: тот же расчёт, новый монтаж.
    fn edits(&mut self, bounce: usize) {
        self.bounce = bounce;
        self.desk.project = film(bounce);
        self.plan = self.desk.plan();
    }

    /// Программу закрыли и открыли: об испорченных файлах она ещё не знает.
    fn reopens(&mut self) {
        self.desk = Desk::open(&film(self.bounce), self.folder);
        self.plan = self.desk.plan();
    }

    /// То же, что делает служба.
    fn keeps(&self) {
        let shelf = &self.desk.stock.shelves.physics;
        let bodies = self.desk.bodies();
        if let Some(kept) = bodies.kept_on(shelf)
            && kept.is_whole(&|| false).is_ok_and(|is_whole| is_whole)
        {
            return;
        }
        let path = bodies.place_on(shelf).unwrap();
        shelf.make_room().unwrap();
        let draft = path.with_extension("draft");
        ended(&bodies.record(&draft, Arc::new(|| {}))).unwrap();
        if shelf.is_taken_by_spoiled(&path) {
            KeptShelf::remove(std::slice::from_ref(&path)).unwrap();
        }
        assert!(
            !path.exists(),
            "целый файл не переписывают: {:#?}",
            self.story
        );
        fs::rename(&draft, &path).unwrap();
        bodies.stands_at(&path, shelf).unwrap();
    }

    fn harms(&self, how: usize, at: usize) {
        let files = self.folder.files();
        let Some(file) = files.get(at % files.len().max(1)) else {
            return;
        };
        let mut bytes = fs::read(file).unwrap();
        let place = at % bytes.len();
        match how {
            0 => {
                bytes[place] ^= 0x40;
                fs::write(file, bytes).unwrap();
            }
            1 => fs::write(file, &bytes[..place]).unwrap(),
            2 => fs::remove_file(file).unwrap(),
            _ => fs::remove_dir_all(file.parent().unwrap()).unwrap(),
        }
    }

    fn takes_a_step(&mut self, dice: &mut Dice) {
        let (step, at) = (dice.below(16), dice.below(100_000));
        self.story.push(format!("{step} ({at})"));
        match step {
            0..=6 => self.looks(at % MOMENTS.len()),
            7 | 8 => self.edits(at % BOUNCES.len()),
            9 | 10 => self.keeps(),
            11..=14 => self.harms(step - 11, at),
            _ => self.reopens(),
        }
    }
}

fn asked() -> Range<u64> {
    let Ok(asked) = std::env::var(ASKED_BY) else {
        return USUAL;
    };
    let (from, to) = asked.split_once("..").unwrap();
    from.parse().unwrap()..to.parse().unwrap()
}

#[test]
fn a_frame_always_comes_whatever_happens_to_the_files() {
    let mut known = HashMap::new();
    for seed in asked() {
        eprintln!("последовательность {seed}");
        let folder = Folder::new("life");
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66);
        let mut life = Life::new(&folder, &mut known);
        for _ in 0..STEPS {
            life.takes_a_step(&mut dice);
        }
        life.looks(3);
    }
}
