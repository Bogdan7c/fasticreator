//! Очистка голоса клипов от шума.
//!
//! Сеть считает звук файла кусками по минуте и складывает их на диск. Читатель клипа берёт
//! исходный звук и готовые куски и смешивает их по силе очистки, поэтому ползунок силы ничего
//! не пересчитывает. Минута, которой ещё нет, звучит как в исходнике и сменяется чистой, как
//! только та появится. После перезапуска программы и при экспорте куски берутся готовыми.
mod shelf;
mod sound;
mod worker;

pub use worker::{CleaningProgress, VoiceCleaner, clean_now};

pub(crate) use sound::{Entrance, OpenVoice};

use crate::time::MediaTime;

/// С какой частотой отсчётов хранится чистый звук: с такой его отдаёт сеть.
const RATE: u32 = neural::voice::RATE;
/// Длина куска в секундах. Кусок считается около секунды: долгая запись начинает звучать
/// чисто почти сразу, а перестановка клипов не заставляет считать лишнее.
const PIECE_SECONDS: i64 = 60;
/// Отсчётов в куске без хвоста.
const PIECE: i64 = PIECE_SECONDS * RATE as i64;
/// Хвост куска, который повторяет начало следующего: на нём один плавно сменяет другой.
const SEAM: i64 = RATE as i64 / 100;

/// Номер куска от начала файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(crate) struct Piece(pub(crate) u64);

impl Piece {
    /// Кусок, в который попадает момент файла.
    pub(crate) fn at(moment: MediaTime) -> Self {
        Self::of_sample(moment.to_samples(RATE))
    }

    fn of_sample(sample: i64) -> Self {
        Self(u64::try_from(sample / PIECE).unwrap_or(0))
    }

    /// Первый отсчёт куска от начала файла.
    fn start(self) -> i64 {
        i64::try_from(self.0).map_or(i64::MAX, |number| number.saturating_mul(PIECE))
    }

    fn previous(self) -> Option<Self> {
        self.0.checked_sub(1).map(Self)
    }
}

/// Куски, которые закрывают отрезок файла.
pub(crate) fn pieces_between(first: MediaTime, last: MediaTime) -> impl Iterator<Item = Piece> {
    (Piece::at(first).0..=Piece::at(last).0).map(Piece)
}

#[cfg(test)]
mod tests;
