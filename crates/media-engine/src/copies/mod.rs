//! Покадровые копии файлов: каждому кадру исходника отвечает кадр копии. Так хранятся лёгкие копии ([`crate::proxies`]),
//! материал без шума ([`crate::denoise`]) и с прибавленными деталями ([`crate::detail`]).
//!
//! Файл делится на куски: готовятся только те, что есть в монтаже, и каждый начинает работать, как только лёг на диск.
//! Копия хранит числа исходника до проявки, поэтому цвет, профиль камеры и грейд ложатся на неё так же, как на
//! оригинал.
mod need;
mod shelf;

pub use need::{CopyNeed, away_from};
pub use shelf::CopyShelf;
pub(crate) use shelf::{About, CopyFrame, FILM};

use crate::{
    fingerprint::Fingerprint,
    time::{MediaRange, MediaTime},
};
use serde::{Deserialize, Serialize};
use std::{
    hash::Hash,
    path::{Path, PathBuf},
};

/// Чем одна копия файла отличается от другой.
pub trait CopyLook: Copy + Eq + Hash + std::fmt::Debug {
    /// Длина куска. Не настройка: от неё зависят имена готовых кусков, а выбирать тут нечего. Короче — лишние
    /// запуски помощника, длиннее — дольше ждать первый готовый кусок и больше терять, если работу прервали.
    const PART: MediaTime;
    /// Растёт, когда тот же файл должен дать другую копию.
    const VERSION: u32;

    /// Числа, по которым различаются имена готовых кусков.
    fn numbers(self) -> Vec<u32>;
}

/// Число, которое меняется вместе с файлом. `None` — файла нет на месте.
pub fn file_mark(file: &Path) -> Option<u64> {
    Fingerprint::of_file(file).ok().map(|mark| mark.number())
}

/// Какой кусок какого файла.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CopyPart<L> {
    pub source: PathBuf,
    pub look: L,
    pub number: u32,
}

impl<L: CopyLook> CopyPart<L> {
    pub(crate) fn number_at(at: MediaTime) -> u32 {
        (at.ticks().max(0) / L::PART.ticks()) as u32
    }

    pub(crate) fn span(&self) -> MediaRange {
        let edge = |number: u32| MediaTime::from_ticks(i64::from(number) * L::PART.ticks());
        MediaRange::new(edge(self.number), edge(self.number + 1))
    }

    /// Куски, которые покрывают отрезок файла.
    pub fn covering(source: &Path, look: L, used: MediaRange) -> Vec<Self> {
        let last = MediaTime::from_ticks((used.end.ticks() - 1).max(used.start.ticks()));
        (Self::number_at(used.start)..=Self::number_at(last))
            .map(|number| Self {
                source: source.to_owned(),
                look,
                number,
            })
            .collect()
    }
}

/// Папка недописанного куска: после сбоя или отмены её не остаётся.
pub(crate) struct Unfinished(PathBuf);

impl Unfinished {
    /// Заводит папку рядом с будущим куском `target`.
    pub(crate) fn beside(target: PathBuf) -> crate::error::Result<Self> {
        let folder = target.with_extension(format!("{}.part", std::process::id()));
        std::fs::create_dir_all(&folder).map_err(|error| crate::error::EngineError::Output {
            path: target,
            reason: error.to_string(),
        })?;
        Ok(Self(folder))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if self.0.exists()
            && let Err(error) = std::fs::remove_dir_all(&self.0)
        {
            eprintln!("Недописанный кусок не убран: {error}");
        }
    }
}
