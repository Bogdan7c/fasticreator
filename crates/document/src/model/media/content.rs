//! Сессионный адрес содержимого источника, независимый от курсора истории документа.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::file_stamp::ContentMark;
use crate::model::ids::MediaId;
use crate::model::source_color::SourceColor;

/// Ревизия привязки источника к файлу; в файл проекта не записывается.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MediaRevision(u64);

impl MediaRevision {
    /// Исходная ревизия нового источника.
    pub const INITIAL: Self = Self(0);

    /// Номер ревизии: по нему работа в стороне узнаёт, что источнику уже нашли другой файл.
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
    pub const fn revision(self) -> MediaRevision {
        self.revision
    }
}

/// Адрес картинки источника. Тот же файл с другим профилем цвета выглядит иначе, а звучит так
/// же: поэтому миниатюры помнят [`PictureKey`], а волны — [`MediaContentKey`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PictureKey {
    content: MediaContentKey,
    color: SourceColor,
}

impl PictureKey {
    pub(super) const fn new(content: MediaContentKey, color: SourceColor) -> Self {
        Self { content, color }
    }

    pub const fn content(self) -> MediaContentKey {
        self.content
    }

    pub const fn media(self) -> MediaId {
        self.content.media()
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
/// MediaId у источника один на всю жизнь, а файл под ним меняют. Общая последовательность различает
/// перепривязки одного источника, даже если прежнюю отменили.
#[derive(Debug, Clone)]
pub(super) struct RevisionSequence(Arc<AtomicU64>);

impl Default for RevisionSequence {
    fn default() -> Self {
        Self(Arc::new(AtomicU64::new(1)))
    }
}

impl RevisionSequence {
    #[expect(
        clippy::expect_used,
        reason = "счётчик u64 правками не исчерпать, а молчать о повторе номера нельзя"
    )]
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

/// Какое содержимое у файла источника, насколько это известно.
///
/// Это факт о мире, а не выбор человека: в сохранённое содержимое проекта он не входит, и `Ctrl+Z` его не возвращает.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct KnownContent {
    /// `None` — файл ещё не смотрели или прочесть его не вышло.
    now: Option<ContentMark>,
    /// Каким его увидели впервые. К этому содержимому относят посчитанное, которое своей приметы не помнит: так было в проектах, где её ещё не записывали.
    first: Option<ContentMark>,
}

impl KnownContent {
    pub(super) fn of(now: Option<ContentMark>, first: Option<ContentMark>) -> Self {
        Self {
            now,
            first: first.or(now),
        }
    }

    pub(super) const fn now(self) -> Option<ContentMark> {
        self.now
    }

    pub(super) const fn first(self) -> Option<ContentMark> {
        self.first
    }

    /// Файл посмотрели ещё раз.
    pub(super) fn look(&mut self, now: Option<ContentMark>) {
        *self = Self::of(now, self.first);
    }

    /// Знают ли оба одно и то же. Равенство о приметах молчит.
    pub(super) fn is_same(self, other: Self) -> bool {
        (self.now, self.first) == (other.now, other.first)
    }

    /// Один и тот же файл видели двое, и один из них знает больше.
    pub(super) fn or(self, other: Self) -> Self {
        Self {
            now: self.now.or(other.now),
            first: self.first.or(other.first),
        }
    }
}

impl PartialEq for KnownContent {
    fn eq(&self, _other: &Self) -> bool {
        // Старому проекту примету дописывают при первом взгляде на файл. «Несохранённым» он от этого не становится.
        true
    }
}
