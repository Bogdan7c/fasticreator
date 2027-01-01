//! Случайная жизнь папки рядом с проектом: пишут, правят, отменяют, ветвят, сохраняют под своим и под новым именем, останавливают, портят и теряют.
//!
//! Модель проста: что записали, то и лежит, пока его не убрал человек или не испортил диск. Уйти само вправе только то, на что не ссылаются ни записанный проект, ни открытые ветки, ни
//! отмена.
use super::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
};

/// Сколько последовательностей в обычном прогоне и сколько в каждой шагов.
const USUAL: Range<u64> = 0..10;
const STEPS: usize = 40;
/// `FASTICREATOR_RANDOM_KEEPING=<сколько>` или `<от>..<до>`: больше или одну упавшую.
const ASKED_BY: &str = "FASTICREATOR_RANDOM_KEEPING";
/// Сколько веток заводят самое большее.
const MOST_BRANCHES: usize = 3;
/// Упругость, от которой зависит падение, в сотых. Их мало: к прежнему падению надо возвращаться.
const BOUNCES: [u8; 4] = [10, 35, 60, 90];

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

/// Что мы знаем о папках, не заглядывая в них.
struct Life {
    lab: Lab,
    /// Под каким именем проект сейчас и сколько имён уже было.
    names: usize,
    /// Имя файла для каждого падения, какое встречалось.
    called: BTreeMap<u8, PathBuf>,
    contents: BTreeMap<PathBuf, Vec<u8>>,
    /// Что лежит рядом с нынешним файлом проекта.
    kept: BTreeSet<u8>,
    /// На какие падения ссылается записанный файл.
    saved: BTreeSet<u8>,
    /// К каким вернёт отмена и к каким — повтор отменённого.
    past: Vec<u8>,
    undone: Vec<u8>,
    /// Папки прежних имён и что в них было, когда проект ушёл.
    left: Vec<(PathBuf, BTreeSet<PathBuf>)>,
    story: Vec<String>,
}

impl Life {
    fn new() -> Self {
        let lab = Lab::unsaved();
        let mut own = Self {
            lab,
            names: 0,
            called: BTreeMap::new(),
            contents: BTreeMap::new(),
            kept: BTreeSet::new(),
            saved: BTreeSet::new(),
            past: Vec::new(),
            undone: Vec::new(),
            left: Vec::new(),
            story: Vec::new(),
        };
        own.bounces(BOUNCES[0]);
        own.saves_as();
        own
    }

    fn name(&self) -> String {
        format!("film{}", self.names)
    }

    fn folder(&self) -> PathBuf {
        self.lab
            .folders
            .beside(&format!("{}.fcreator", self.name()))
    }

    fn bounces(&mut self, bounce: u8) {
        let before = self.falls().first().copied();
        if before == Some(bounce) {
            return;
        }
        self.past.extend(before);
        self.undone.clear();
        self.lab.bounces(f32::from(bounce) / 100.0);
    }

    /// Падения всех веток открытого проекта; первой стоит та, что на экране.
    fn falls(&self) -> Vec<u8> {
        let everywhere = self.lab.bench.host.everywhere();
        let shown = everywhere.shown;
        let mut open = everywhere.documents;
        open.sort_by_key(|own| own.variant != shown);
        let bounce_of = |film: &Project| {
            let mut clips = film.clips_everywhere();
            let clip = clips.find(|clip| clip.name() == "Буква")?;
            let KnobValue::Number(bounce) = clip
                .physics()?
                .value_at(PhysicsKnob::Bounce.id(), Time::ZERO)?
            else {
                return None;
            };
            Some((bounce * 100.0).round() as u8)
        };
        let falls = open.iter().filter_map(|own| bounce_of(&own.document));
        falls.collect()
    }

    fn on_disk(&self) -> BTreeSet<PathBuf> {
        let files = self.lab.beside_of(&self.name());
        files.into_iter().collect()
    }

    fn keeps(&mut self) {
        let fall = self.falls()[0];
        let kept = self.lab.keeps();
        let is_there = self.kept.contains(&fall);
        assert_eq!(kept["was_ready"], is_there, "{:#?}", self.story);
        let name = PathBuf::from(format!("{}.physics", kept["physics"].as_str().unwrap()));
        let bytes = fs::read(self.folder().join(&name)).unwrap();
        let before = self
            .contents
            .entry(name.clone())
            .or_insert_with(|| bytes.clone());
        assert_eq!(*before, bytes, "под одним именем всегда одно и то же");
        assert_eq!(
            *self.called.entry(fall).or_insert_with(|| name.clone()),
            name
        );
        self.kept.insert(fall);
    }

    fn stops_keeping(&mut self) {
        if !self.kept.contains(&self.falls()[0]) {
            self.lab.stops(self.lab.begins());
            self.lab.paper.waits(false);
        }
    }

    /// Человек убирает физику сам. Нужное другой ветке — только со второго слова.
    fn removes(&mut self, what: &str) {
        let falls = self.falls();
        let job = self.lab.asks(FORGET, json!({ "what": what }));
        let is_shared = self.kept.contains(&falls[0]) && falls[1..].contains(&falls[0]);
        match self.lab.bench.ended(job) {
            JobState::Done { .. } => {
                assert!(!is_shared || what == "montage_anyway", "{:#?}", self.story);
                let disk = self.on_disk();
                let gone = |fall: &u8| !disk.contains(&self.folder().join(&self.called[fall]));
                let removed: Vec<_> = self.kept.iter().copied().filter(gone).collect();
                let mut others = falls[1..].iter().filter(|fall| **fall != falls[0]);
                assert!(
                    !others.any(|fall| removed.contains(fall)),
                    "{:#?}",
                    self.story
                );
                self.kept.retain(|fall| !removed.contains(fall));
                assert!(!self.kept.contains(&falls[0]), "просили убрать именно это");
            }
            JobState::Failed { .. } => {
                // У ветки без своего файла неизвестно, не играет ли она из прежнего: и об этом спрашивают.
                let is_unclear = falls[1..].iter().any(|fall| !self.kept.contains(fall));
                // Об испорченном здесь ещё не знают: лежит — значит, спрашивают и о нём.
                let has_a_reason = is_shared || is_unclear && !self.on_disk().is_empty();
                assert!(has_a_reason && what == "montage", "{:#?}", self.story);
            }
            other => panic!("{other:?}: {:#?}", self.story),
        }
    }

    fn saves(&mut self) {
        self.lab.bench.person(EditorCommand::AddMarker {
            at: Time::try_from_secs_f64(self.story.len() as f64 / 10.0).unwrap(),
        });
        // Метка — тоже правка, и отмена вернёт к ней.
        self.past.push(self.falls()[0]);
        self.undone.clear();
        self.lab.saves();
        self.has_saved();
    }

    fn has_saved(&mut self) {
        self.saved = self.falls().into_iter().collect();
        // Само уходит только то, на что никто не ссылается.
        let needed = self.needed();
        let disk = self.on_disk();
        let folder = self.folder();
        let is_there = |fall: &u8| disk.contains(&folder.join(&self.called[fall]));
        self.kept
            .retain(|fall| needed.contains(fall) || is_there(fall));
    }

    fn saves_as(&mut self) {
        if self.names > 0 {
            let folder = self.folder();
            self.left.push((folder, self.on_disk()));
        }
        self.names += 1;
        self.lab.saves_as(&self.name());
        self.has_saved();
    }

    /// Закрыли без записи и открыли снова: ветки и падения те, что записаны, а отменять нечего.
    fn reopens(&mut self) {
        self.lab.reopens(&self.name());
        self.past.clear();
        self.undone.clear();
        let falls: BTreeSet<_> = self.falls().into_iter().collect();
        assert_eq!(falls, self.saved, "{:#?}", self.story);
    }

    fn undoes(&mut self) {
        let Some(before) = self.past.pop() else {
            return;
        };
        self.undone.push(self.falls()[0]);
        let session = self.lab.bench.host.session();
        session.undo(self.lab.bench.owner).unwrap();
        assert_eq!(self.falls()[0], before, "{:#?}", self.story);
    }

    fn redoes(&mut self) {
        let Some(after) = self.undone.pop() else {
            return;
        };
        self.past.push(self.falls()[0]);
        let session = self.lab.bench.host.session();
        session.redo(self.lab.bench.owner).unwrap();
        assert_eq!(self.falls()[0], after, "{:#?}", self.story);
    }

    fn branches(&mut self) {
        if self.falls().len() <= MOST_BRANCHES {
            let wanted = MakeVariant {
                name: format!("Ветка {}", self.story.len()),
                parent: VariantId::MAIN,
                at: None,
            };
            let session = self.lab.bench.host.session();
            session.make_variant(self.lab.bench.owner, &wanted).unwrap();
        }
    }

    /// Второе окно ничего рядом с нашим проектом не меняет.
    fn meets_another_window(&self) {
        let before = self.on_disk();
        let other = Lab::beside(self.lab.folders.clone());
        other.reopens(&self.name());
        let not_ours = kernel::reasons::FILE_OPEN_ELSEWHERE;
        for action in [KEEP, FORGET] {
            assert_eq!(*other.why(other.asks(action, json!({}))), *not_ours);
        }
        assert_eq!(self.on_disk(), before);
    }

    fn spoils(&mut self, at: usize) {
        let kept: Vec<_> = self.kept.iter().copied().collect();
        let Some(fall) = (!kept.is_empty()).then(|| kept[at % kept.len()]) else {
            return;
        };
        let path = self.folder().join(&self.called[&fall]);
        let mut bytes = fs::read(&path).unwrap();
        let place = at % bytes.len();
        bytes[place] ^= 0x40;
        fs::write(&path, bytes).unwrap();
        self.kept.remove(&fall);
    }

    fn loses_the_folder(&mut self) {
        let _ = fs::remove_dir_all(self.folder());
        self.kept.clear();
    }

    /// На что ещё ссылаются.
    fn needed(&self) -> BTreeSet<u8> {
        let open = self.falls().into_iter();
        let past = self.past.iter().chain(&self.undone).copied();
        open.chain(past).chain(self.saved.iter().copied()).collect()
    }

    fn takes_a_step(&mut self, dice: &mut Dice) {
        let (step, at) = (dice.below(20), dice.below(10_000));
        self.story
            .push(format!("{step} ({at}): {:?}", self.falls()));
        match step {
            0..=3 => self.bounces(BOUNCES[at % BOUNCES.len()]),
            4..=7 => self.keeps(),
            8 => self.stops_keeping(),
            9 => self.removes("montage"),
            10 => self.removes("montage_anyway"),
            11 => self.undoes(),
            12 => self.redoes(),
            13 => self.branches(),
            14 | 15 => self.saves(),
            16 => self.saves_as(),
            17 => self.reopens(),
            18 if at.is_multiple_of(2) => self.spoils(at / 2),
            18 => self.loses_the_folder(),
            _ => self.meets_another_window(),
        }
        self.holds_true();
    }

    /// То, ради чего всё это: ни один нужный расчёт не пропал и не изменился, а прежние проекты целы.
    fn holds_true(&self) {
        let folder = self.folder();
        for fall in self.needed().intersection(&self.kept) {
            let name = &self.called[fall];
            let bytes = fs::read(folder.join(name)).ok();
            let is_whole = bytes.as_ref() == Some(&self.contents[name]);
            assert!(is_whole, "пропало падение {fall}: {:#?}", self.story);
        }
        for (folder, files) in &self.left {
            let now = KeptShelf::files_in(folder).unwrap();
            assert_eq!(now.into_iter().collect::<BTreeSet<_>>(), *files);
        }
    }
}

fn asked() -> Range<u64> {
    let Ok(asked) = std::env::var(ASKED_BY) else {
        return USUAL;
    };
    let number = |text: &str| text.trim().parse().unwrap();
    match asked.split_once("..") {
        Some((from, to)) => number(from)..number(to),
        None => 0..number(&asked),
    }
}

#[test]
fn a_fall_the_project_refers_to_never_disappears() {
    for seed in asked() {
        eprintln!("последовательность {seed}");
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0x5DEE_CE66);
        let mut life = Life::new();
        for _ in 0..STEPS {
            life.takes_a_step(&mut dice);
        }
    }
}
