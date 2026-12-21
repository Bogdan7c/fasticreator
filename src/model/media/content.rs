//! Сессионный адрес содержимого источника, независимый от курсора истории документа.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::model::ids::MediaId;

/// Ревизия привязки источника к файлу; в файл проекта не записывается.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaRevision(u64);

impl MediaRevision {
    /// Исходная ревизия нового источника.
    pub const INITIAL: Self = Self(0);

    /// Номер ревизии для диагностики и имён ресурсов.
    #[cfg(test)]
    pub const fn value(self) -> u64 {
        self.0
    }
}

/// Идентификатор источника и конкретная ревизия его привязки.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaContentKey {
    media: MediaId,
    revision: MediaRevision,
}

impl MediaContentKey {
    /// Создать адрес может только владелец источника.
    pub(super) const fn new(media: MediaId, revision: MediaRevision) -> Self {
        Self { media, revision }
    }

    /// Устойчивый идентификатор источника документа.
    pub const fn media(self) -> MediaId {
        self.media
    }

    /// Ревизия содержимого, к которому относится результат.
    #[cfg(test)]
    pub const fn revision(self) -> MediaRevision {
        self.revision
    }
}

/// Текущая ревизия снимка и общий для его веток источник следующих номеров.
///
/// Clone копирует текущую ревизию, но разделяет счётчик с другими снимками источника.
/// Поэтому Undo возвращает прежний адрес, а новая правка после Undo получает ещё не
/// использованный номер. Сам счётчик никогда не откатывается вместе с документом.
#[derive(Debug, Clone)]
pub(super) struct ContentRevision {
    current: MediaRevision,
    sequence: RevisionSequence,
}

impl ContentRevision {
    pub(super) fn new() -> Self {
        Self {
            current: MediaRevision::INITIAL,
            sequence: RevisionSequence::default(),
        }
    }

    /// Реестр выдаёт адрес новому источнику из общего сессионного счётчика.
    pub(super) fn allocated_by(sequence: &RevisionSequence) -> Self {
        Self {
            current: sequence.allocate(),
            sequence: sequence.clone(),
        }
    }

    pub(super) const fn current(&self) -> MediaRevision {
        self.current
    }

    pub(super) fn advance(&mut self) {
        self.current = self.sequence.allocate();
    }
}

/// Общий счётчик реестра: снимки истории не откатывают выдачу номеров.
///
/// Новый источник после Undo может получить прежний MediaId. Общая последовательность
/// различает и эти источники, и разные перепривязки одного источника.
#[derive(Debug, Clone)]
pub(super) struct RevisionSequence(Arc<AtomicU64>);

impl Default for RevisionSequence {
    fn default() -> Self {
        Self(Arc::new(AtomicU64::new(1)))
    }
}

impl RevisionSequence {
    fn allocate(&self) -> MediaRevision {
        // Нужна только уникальность номера; публикация данных происходит через владельца
        // документа, поэтому счётчику не нужна синхронизация чтения остальных полей.
        let number = self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |next| {
                next.checked_add(1)
            })
            .expect("исчерпаны номера ревизий содержимого источника");
        MediaRevision(number)
    }
}

impl PartialEq for RevisionSequence {
    fn eq(&self, _other: &Self) -> bool {
        // Счётчик выдачи адресов не входит в сохранённое содержимое реестра.
        true
    }
}

impl PartialEq for ContentRevision {
    fn eq(&self, _other: &Self) -> bool {
        // Ревизия — состояние кэша, а не содержимое файла проекта. Dirty определяется
        // путём и метаданными источника: возвращение к сохранённому пути снимает Dirty,
        // даже если промежуточная перепривязка выдала другой сессионный номер.
        true
    }
}
