//! Физика монтажа: из клипов получаются тела, из ручек — записи шагов, а из ответа видеокарты — места клипов.
//!
//! Расчёт идёт в своём потоке. Плеер и экспорт ждут нужного им шага, интерфейс — никогда: он берёт последнее, что
//! уже посчитано.
//!
//! Места тел лежат в видеопамяти, и рисование читает их там же. Процессор передаёт номера шагов, а получает удары и
//! ответы о тех немногих клипах, о которых спросило окно.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `actor` | Кто падает: клип вместе со своими кусками, его части и их место в любой момент |
//! | `films` | Силуэты картинок, графики и вырезанных людей: снимок клипа, обведённый контуром |
//! | `cast` | Все тела мира с их формами |
//! | `lattice` | Сетка узелков под гибкой картинкой |
//! | `limp` | Мягкое, ткань и верёвки, разобранные на узелки и связи |
//! | `matter` | Вода, песок, снег: сетка, сколько крупинок и откуда |
//! | `fasten` | За что держатся верёвки, пружины и шарниры |
//! | `pull` | Каждый шаг гибкого: кого ведут, как упруги связи и где точки, за которые они держатся |
//! | `script` | Запись каждого шага: кого ведут, кого отпустили, какая погода |
//! | `weather` | Что силы монтажа делают с воздухом и тяжестью; тем же пользуются и частицы |
//! | `rig` | Скелеты клипов: из каких тел сложена картинка каждого |
//! | `track` | Посчитанное: лента в видеопамяти, отпечатки и удары |
//! | `stage` | Тела глазами клипов: позы для рисования |
//! | `answers` | Короткие ответы окну о названных клипах |
//! | `basis` | Что из прежнего расчёта пригодилось и почему остальное считают заново: словами |
//! | `kept`, `head` | Посчитанное файлом рядом с проектом: лента кусками, суммы и описание |
//! | `shelf` | Папка с такими файлами: имена, и какой подойдёт миру |
//! | `likeness` | Те же ли это предметы, если тела собрал другой компьютер |
//! | `health` | Каким файлам в этом сеансе уже не верят |
//! | `needs`, `luggage`, `abandoned` | Кому файлы ещё нужны, переезд за проектом и уборка |
//! | `keeping`, `recording` | Запись такого файла: дело потока расчёта и глаза того, кто о ней попросил |
//! | `shelved`, `known` | Физика монтажа, какой её знает диск, и что из этого знает окно |
//! | `works` | Поток расчёта и память готовых миров |
mod abandoned;
mod across;
mod actor;
mod answers;
mod basis;
mod cast;
mod failure;
mod fasten;
mod films;
mod gas;
mod head;
mod health;
mod keeping;
mod kept;
mod known;
mod lattice;
mod likeness;
mod limp;
mod listed;
mod luggage;
mod matter;
mod needs;
#[cfg(any(test, feature = "test-support"))]
mod paper;
mod pull;
mod recording;
mod rig;
mod script;
mod shelf;
mod shelved;
mod stage;
mod standing;
mod track;
mod waves;
mod weather;
mod works;

#[cfg(any(test, feature = "test-support"))]
pub use failure::on_purpose;
pub(super) use films::Look;
pub use films::Stock;
pub use health::{is_replaced, is_spoiling};
pub use known::ShownWorld;
pub use luggage::{Aside, Copied, Luggage, LuggagePiece, NotRemoved, There};
pub use needs::{Needing, Shared, Sorted};
#[cfg(any(test, feature = "test-support"))]
pub use paper::PaperPhysics;
pub use recording::{FinalBodies, KeepFailure, KeptFile, NotWhole, Recording};
pub use shelf::{KeptShelf, folder_beside};
pub use shelved::{DocumentPrint, MontagePhysics};
pub(crate) use stage::absent_in;
pub(super) use stage::{Posed, carrier_posture_at, line_posture_at, stage_of};
pub use standing::{CountedOn, KeptStanding, KeptTrouble, TRIES};
pub(super) use weather::{Weather, full::GRAVITY};
pub use works::SolidsWorks;
pub(crate) use works::Valve;

use crate::model::{mask::MaskVector, settings::FrameSize};

/// Перевод точек кадра в единицы расчёта.
///
/// Единица — сто точек в кадре высотой 1080. Все пороги решателя подобраны под тела размером около единицы, поэтому
/// в 4K и в вертикальном кадре буквы падают одинаково.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Units {
    /// Точек кадра в одной единице.
    pub(super) pixels: f32,
}

impl Units {
    pub(super) const FRAME_HEIGHT: f32 = 10.8;

    pub(super) fn of(frame: FrameSize) -> Self {
        Self {
            pixels: frame.height() as f32 / Self::FRAME_HEIGHT,
        }
    }

    fn length(self, pixels: f32) -> f32 {
        pixels / self.pixels
    }

    fn point(self, place: MaskVector) -> [f32; 2] {
        [self.length(place.x), self.length(place.y)]
    }

    fn on_frame(self, [x, y]: [f32; 2]) -> MaskVector {
        MaskVector::new(x * self.pixels, y * self.pixels)
    }
}

#[cfg(test)]
pub(crate) mod awaited_tests;
#[cfg(test)]
mod basis_tests;
#[cfg(test)]
mod essence_tests;
#[cfg(test)]
mod failure_tests;
#[cfg(test)]
mod form_tests;
#[cfg(test)]
mod gas_tests;
#[cfg(test)]
mod hit_tests;
#[cfg(test)]
mod kept_life_tests;
#[cfg(test)]
pub(crate) mod kept_tests;
#[cfg(test)]
mod lead_tests;
#[cfg(test)]
mod limp_tests;
#[cfg(test)]
mod matter_tests;
#[cfg(test)]
mod needs_tests;
#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod replaced_tests;
#[cfg(test)]
mod shard_tests;
#[cfg(test)]
mod tape_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod together_tests;
#[cfg(test)]
mod trust_tests;
#[cfg(test)]
mod waves_tests;
