//! Сколько стоит кадр каждого куска монтажа, если рисовать его вживую. По этим числам видно, что
//! компьютер не успевает и что надо подготовить впрок.
//!
//! Одни цены взвешивает помощник, другие окно замечает само, пока монтаж играет. Пишут они в разные
//! файлы, поэтому друг другу не мешают. Цена привязана к отпечатку: поправили кусок — взвесят заново.
use super::cache_folder::cache_folder;
use media_engine::stacks::StackPrint;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fs, io, path::PathBuf, time::Duration};

const FOLDER: &str = "frame-costs";
/// Растёт, когда прежние замеры больше нельзя сравнивать с новыми.
const VERSION: u32 = 3;
/// Столько цен помнит один файл. Самые старые забываются.
const MOST: usize = 20_000;

/// Как кусок показывают: и мелкий кадр, и лёгкие копии вместо файлов обходятся дешевле.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct SeenAs {
    pub(crate) width: u32,
    pub(crate) footage: Footage,
}

/// Что читают клипы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Footage {
    #[default]
    Originals,
    Proxies,
}

/// Кусок монтажа и то, как его показывают.
type Place = (u64, SeenAs);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Pace {
    /// Столько микросекунд занимает кадр.
    Takes(u64),
    /// Кадры терялись на глазах: сколько бы ни показал замер, вживую кусок не успевает.
    Stumbles,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Record {
    version: u32,
    card: String,
    /// По порядку: новые в конце.
    costs: Vec<(Place, Pace)>,
}

/// Цены из одного файла.
#[derive(Debug, Clone)]
struct Book {
    file: PathBuf,
    record: Record,
    places: HashMap<Place, usize>,
    is_changed: bool,
}

impl Book {
    fn open(file: PathBuf, card: &str) -> Self {
        let read = || serde_json::from_slice::<Record>(&fs::read(&file).ok()?).ok();
        let record = read()
            // Чужая карта, прежняя версия и битый файл значат одно: взвешивать надо заново.
            .filter(|record| record.version == VERSION && record.card == card)
            .unwrap_or_else(|| Record {
                version: VERSION,
                card: card.to_owned(),
                costs: Vec::new(),
            });
        let mut book = Self {
            file,
            record,
            places: HashMap::new(),
            is_changed: false,
        };
        book.find_places();
        book
    }

    fn find_places(&mut self) {
        let costs = self.record.costs.iter().enumerate();
        self.places = costs.map(|(number, (place, _))| (*place, number)).collect();
    }

    fn get(&self, place: Place) -> Option<Pace> {
        let number = *self.places.get(&place)?;
        self.record.costs.get(number).map(|(_, pace)| *pace)
    }

    fn set(&mut self, place: Place, pace: Pace) {
        self.is_changed = true;
        if let Some(number) = self.places.get(&place) {
            self.record.costs[*number].1 = pace;
            return;
        }
        self.places.insert(place, self.record.costs.len());
        self.record.costs.push((place, pace));
    }

    fn save(&mut self) {
        if !std::mem::take(&mut self.is_changed) {
            return;
        }
        let extra = self.record.costs.len().saturating_sub(MOST);
        if extra > 0 {
            self.record.costs.drain(..extra);
            self.find_places();
        }
        if let Err(error) = self.write() {
            // До перезапуска цены всё равно известны.
            eprintln!("Цены кадров не записаны: {error}");
        }
    }

    fn write(&self) -> io::Result<()> {
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder)?;
        }
        let part = format!("{}.part", std::process::id());
        let unfinished = self.file.with_extension(part);
        fs::write(&unfinished, serde_json::to_vec(&self.record)?)?;
        fs::rename(unfinished, &self.file)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FrameCosts {
    card: String,
    weighed: Book,
    played: Book,
}

impl FrameCosts {
    /// Цены для видеокарты `card`: её название вместе с драйвером.
    pub(crate) fn of_card(card: &str) -> Self {
        Self::within(cache_folder(FOLDER), card)
    }

    pub(crate) fn within(folder: PathBuf, card: &str) -> Self {
        Self {
            card: card.to_owned(),
            weighed: Book::open(folder.join("weighed.json"), card),
            played: Book::open(folder.join("played.json"), card),
        }
    }

    /// То, что замечено при проигрывании, точнее: оно идёт первым.
    pub(crate) fn of(&self, print: StackPrint, seen: SeenAs) -> Option<Pace> {
        let place = (print.number(), seen);
        self.played.get(place).or_else(|| self.weighed.get(place))
    }

    pub(crate) fn weighed(&mut self, print: StackPrint, seen: SeenAs, cost: Duration) {
        let cost = Pace::Takes(cost.as_micros() as u64);
        self.weighed.set((print.number(), seen), cost);
    }

    /// Кусок, который однажды споткнулся, споткнувшимся и остаётся: иначе он то готовился бы
    /// впрок, то нет.
    pub(crate) fn played(&mut self, print: StackPrint, seen: SeenAs, pace: Pace) {
        let place = (print.number(), seen);
        if self.played.get(place) != Some(Pace::Stumbles) {
            self.played.set(place, pace);
        }
    }

    pub(crate) fn save_weighed(&mut self) {
        self.weighed.save();
    }

    pub(crate) fn save_played(&mut self) {
        self.played.save();
    }

    /// Перечитывает цены, которые взвесил другой процесс.
    pub(crate) fn refresh(&mut self) {
        self.weighed = Book::open(self.weighed.file.clone(), &self.card);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    const PRINT: StackPrint = StackPrint::from_number(u64::MAX);
    const COST: Duration = Duration::from_micros(41_500);

    const fn wide(width: u32) -> SeenAs {
        SeenAs {
            width,
            footage: Footage::Originals,
        }
    }

    #[test]
    fn the_window_learns_what_the_helper_weighed_and_trusts_playback_more() {
        let home = TempDir::new("frame-costs");
        let open = |card: &str| FrameCosts::within(home.path().join("costs"), card);
        let mut window = open("Radeon");
        let mut helper = open("Radeon");
        helper.weighed(PRINT, wide(1920), COST);
        helper.save_weighed();
        assert_eq!(window.of(PRINT, wide(1920)), None);
        window.refresh();
        assert_eq!(window.of(PRINT, wide(1920)), Some(Pace::Takes(41_500)));
        assert_eq!(window.of(PRINT, wide(960)), None, "мельче — дешевле");
        let by_proxies = SeenAs {
            footage: Footage::Proxies,
            ..wide(1920)
        };
        assert_eq!(window.of(PRINT, by_proxies), None, "по копиям — тоже");
        window.played(PRINT, wide(1920), Pace::Stumbles);
        window.played(PRINT, wide(1920), Pace::Takes(10));
        window.save_played();
        assert_eq!(open("Radeon").of(PRINT, wide(1920)), Some(Pace::Stumbles));
        assert_eq!(open("GeForce").of(PRINT, wide(1920)), None);
    }

    #[test]
    fn the_oldest_costs_are_forgotten_first() {
        let home = TempDir::new("frame-costs-many");
        let mut costs = FrameCosts::within(home.path().to_owned(), "card");
        for number in 0..MOST as u64 + 5 {
            costs.weighed(StackPrint::from_number(number), wide(8), COST);
        }
        costs.save_weighed();
        let known = |number| costs.of(StackPrint::from_number(number), wide(8));
        assert_eq!(known(4), None);
        assert_eq!(known(5), Some(Pace::Takes(41_500)));
    }
}
