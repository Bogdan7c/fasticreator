//! Учёт переносов: сколько байтов куда переехало и ради чего.
//!
//! Считается то, что произошло на самом деле. Данные, которые процессор положил в промежуточный буфер, а
//! видеокарта переложила дальше, видны в двух строках: это две копии.
use crate::{memory::Purpose, queue::Gpu};
use std::sync::atomic::{AtomicU64, Ordering};

/// Откуда и куда едут байты.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransferDirection {
    /// Процессор пишет в память, которую читает видеокарта.
    ToCard,
    /// Процессор получает байты, посчитанные видеокартой.
    FromCard,
    /// Видеокарта перекладывает байты сама, командой копирования. Запись шейдера сюда не входит.
    WithinCard,
}

impl TransferDirection {
    pub const ALL: [Self; 3] = [Self::ToCard, Self::FromCard, Self::WithinCard];
}

/// Ради чего едут байты.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TransferReason {
    /// Наполняют, читают или запоминают память с этим назначением.
    Resource(Purpose),
    /// Вершины, индексы и таблицы, которые готовит процессор.
    Geometry,
    /// Параметры шейдера, которым не хватило места в команде.
    Parameters,
    /// Кадр для процессорного кодека: копирует чужая библиотека, а её владелец сообщает о копии сам.
    Codec,
    /// Картинку читает проверка, а не работа.
    Inspection,
}

const PURPOSES: usize = Purpose::ALL.len();
/// Сколько всего причин.
const REASONS: usize = PURPOSES + 4;

impl TransferReason {
    /// Все причины по порядку номеров.
    pub fn all() -> impl Iterator<Item = Self> {
        let resources = Purpose::ALL.into_iter().map(Self::Resource);
        resources.chain([
            Self::Geometry,
            Self::Parameters,
            Self::Codec,
            Self::Inspection,
        ])
    }

    const fn number(self) -> usize {
        match self {
            Self::Resource(purpose) => purpose as usize,
            Self::Geometry => PURPOSES,
            Self::Parameters => PURPOSES + 1,
            Self::Codec => PURPOSES + 2,
            Self::Inspection => PURPOSES + 3,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Resource(purpose) => purpose.label(),
            Self::Geometry => "Geometry",
            Self::Parameters => "Shader parameters",
            Self::Codec => "Processor codecs",
            Self::Inspection => "Inspection",
        }
    }
}

/// Один перенос.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Transfer {
    pub(crate) direction: TransferDirection,
    pub(crate) reason: TransferReason,
    pub(crate) bytes: u64,
}

/// Сколько перевезли.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Transferred {
    pub bytes: u64,
    pub count: u64,
}

impl Transferred {
    const fn plus(self, other: Self) -> Self {
        Self {
            bytes: self.bytes + other.bytes,
            count: self.count + other.count,
        }
    }

    const fn minus(self, earlier: Self) -> Self {
        Self {
            bytes: self.bytes.saturating_sub(earlier.bytes),
            count: self.count.saturating_sub(earlier.count),
        }
    }
}

#[derive(Default)]
struct Counter {
    bytes: AtomicU64,
    count: AtomicU64,
}

/// Счётчики всех переносов. Без замка: их ведут все потоки сразу.
#[derive(Default)]
pub(crate) struct TransferLedger([[Counter; REASONS]; TransferDirection::ALL.len()]);

impl TransferLedger {
    pub(crate) fn add(&self, transfer: Transfer) {
        // Пустой перенос ничего не перевёз.
        if transfer.bytes == 0 {
            return;
        }
        let counter = &self.0[transfer.direction as usize][transfer.reason.number()];
        counter.bytes.fetch_add(transfer.bytes, Ordering::Relaxed);
        counter.count.fetch_add(1, Ordering::Relaxed);
    }

    fn report(&self) -> TransferReport {
        TransferReport(self.0.each_ref().map(|reasons| {
            reasons.each_ref().map(|counter| Transferred {
                bytes: counter.bytes.load(Ordering::Relaxed),
                count: counter.count.load(Ordering::Relaxed),
            })
        }))
    }
}

/// Снимок учёта переносов с самого открытия видеокарты.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TransferReport([[Transferred; REASONS]; TransferDirection::ALL.len()]);

impl TransferReport {
    pub fn of(&self, direction: TransferDirection, reason: TransferReason) -> Transferred {
        self.0[direction as usize][reason.number()]
    }

    pub fn total(&self, direction: TransferDirection) -> Transferred {
        self.0[direction as usize]
            .iter()
            .copied()
            .fold(Transferred::default(), Transferred::plus)
    }

    /// Что перевезли после снимка `earlier`.
    pub fn since(&self, earlier: &Self) -> Self {
        let mut news = *self;
        for (own, old) in news.0.iter_mut().zip(&earlier.0) {
            for (own, old) in own.iter_mut().zip(old) {
                *own = own.minus(*old);
            }
        }
        news
    }

    /// Непустые строки учёта.
    pub fn entries(
        &self,
    ) -> impl Iterator<Item = (TransferDirection, TransferReason, Transferred)> + '_ {
        TransferDirection::ALL
            .into_iter()
            .flat_map(move |direction| {
                TransferReason::all()
                    .map(move |reason| (direction, reason, self.of(direction, reason)))
                    .filter(|(.., moved)| moved.count > 0)
            })
    }
}

impl Gpu {
    /// Сколько байтов переехало между процессором и видеокартой и внутри неё.
    pub fn transfers(&self) -> TransferReport {
        self.device().transfers.report()
    }

    /// Записывает перенос, который сделал не этот крейт: например, FFmpeg забрал кадр для процессорного кодека.
    pub fn note_transfer(&self, direction: TransferDirection, reason: TransferReason, bytes: u64) {
        self.device().transfers.add(Transfer {
            direction,
            reason,
            bytes,
        });
    }

    /// Сколько байтов видеокарта отдала процессору за всё время. Состояние расчётов сюда попадать не должно.
    pub fn told_processor(&self) -> u64 {
        self.transfers().total(TransferDirection::FromCard).bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_has_its_own_place() {
        let ledger = TransferLedger::default();
        let reasons = || TransferReason::all().zip(1..);
        for direction in TransferDirection::ALL {
            for (reason, bytes) in reasons() {
                ledger.add(Transfer {
                    direction,
                    reason,
                    bytes,
                });
            }
        }
        let report = ledger.report();
        for direction in TransferDirection::ALL {
            for (reason, bytes) in reasons() {
                assert_eq!(
                    report.of(direction, reason),
                    Transferred { bytes, count: 1 },
                    "{direction:?} {reason:?}"
                );
            }
        }
        assert_eq!(report.entries().count(), REASONS * 3);
    }
}
