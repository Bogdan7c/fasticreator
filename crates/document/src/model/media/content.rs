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

/// По тому ли содержимому файла посчитано то, что в проекте хранится готовым: путь предмета или место, где предмет показали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MadeFrom {
    /// По тому, которое в файле и сейчас.
    Current,
    /// Файл с тех пор подменили другим.
    Former,
    /// Файл ещё не смотрели: судить не по чему.
    Unknown,
}

/// Какое содержимое у файла источника, насколько это известно.
///
/// Это факт о мире, а не выбор человека: в сохранённое содержимое проекта он не входит, и `Ctrl+Z` его не возвращает.
#[derive(Debug, Clone, Copy, Default)]
pub struct KnownContent {
    /// `None` — файл ещё не смотрели или прочесть его не вышло.
    now: Option<ContentMark>,
    first: FirstSeen,
}

/// Каким файл увидели впервые. К этому содержимому относят посчитанное, которое своей приметы не помнит: так было в проектах, где её ещё не записывали.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum FirstSeen {
    /// Не смотрели ни разу. Каким увидят, таким он и был: старый проект верит файлу молча.
    #[default]
    Never,
    /// Источнику указали другой путь раньше, чем посмотрели на прежний файл. Переехал тот же или положили новый, не сказать: верят тому, что найдут.
    Moved,
    Seen(ContentMark),
    /// Переписали раньше, чем на него посмотрели: было в нём другое, а какое — уже не узнать.
    Other,
}

/// Так [`FirstSeen::Other`] записан в файле проекта: примета с этим словом не совпадёт никогда.
const OTHER: &str = "other";

impl KnownContent {
    /// Файл только что взяли в проект.
    pub(crate) fn imported(now: Option<ContentMark>) -> Self {
        Self {
            now,
            first: now.map_or(FirstSeen::Never, FirstSeen::Seen),
        }
    }

    /// Каким он записан в файле проекта: нынешнее и первое, если оно другое. Испорченная примета — то же, что неизвестная: терять из-за неё проект незачем.
    pub(crate) fn read(now: Option<&str>, first: Option<&str>) -> Self {
        let mark = |text: Option<&str>| text?.parse().ok();
        let now = mark(now);
        let first = match first {
            Some(OTHER) => FirstSeen::Other,
            first => mark(first)
                .or(now)
                .map_or(FirstSeen::Never, FirstSeen::Seen),
        };
        Self { now, first }
    }

    /// То же, как его записывают.
    pub(crate) fn written(self) -> [Option<String>; 2] {
        let first = match self.first {
            FirstSeen::Seen(first) if Some(first) != self.now => Some(first.to_string()),
            FirstSeen::Other => Some(OTHER.to_owned()),
            FirstSeen::Never | FirstSeen::Moved | FirstSeen::Seen(_) => None,
        };
        [self.now.map(|mark| mark.to_string()), first]
    }

    pub(super) const fn now(self) -> Option<ContentMark> {
        self.now
    }

    pub(super) const fn first(self) -> Option<ContentMark> {
        match self.first {
            FirstSeen::Seen(first) => Some(first),
            FirstSeen::Never | FirstSeen::Moved | FirstSeen::Other => None,
        }
    }

    /// По нынешнему ли содержимому посчитано то, что помнит эту примету. `None` — своей у него нет.
    pub(super) fn made_from(self, mark: Option<ContentMark>) -> MadeFrom {
        let Some(now) = self.now else {
            return MadeFrom::Unknown;
        };
        match (mark, self.first) {
            (Some(made), _) | (None, FirstSeen::Seen(made)) if made != now => MadeFrom::Former,
            (None, FirstSeen::Other) => MadeFrom::Former,
            _ => MadeFrom::Current,
        }
    }

    /// Каким стал файл, если впервые его видели другим.
    pub(super) fn replaced_by(self) -> Option<ContentMark> {
        let is_first = self.made_from(None) == MadeFrom::Current;
        self.now.filter(|_| !is_first)
    }

    /// Указали другой файл: что в нём, скажет тот, кто его прочтёт.
    pub(super) fn moves(&mut self) {
        self.now = None;
        if self.first == FirstSeen::Never {
            self.first = FirstSeen::Moved;
        }
    }

    /// Файл под прежним путём переписали. `now` — что в нём теперь, если это удалось прочесть.
    pub(super) fn is_rewritten(&mut self, now: Option<ContentMark>) {
        self.now = now;
        self.first = match (self.first, now) {
            (FirstSeen::Never, _) => FirstSeen::Other,
            (FirstSeen::Moved, Some(now)) => FirstSeen::Seen(now),
            (first, _) => first,
        };
    }

    /// На файл посмотрели, и никто его не менял.
    pub(super) fn is_seen(&mut self, now: ContentMark) {
        self.now = Some(now);
        if matches!(self.first, FirstSeen::Never | FirstSeen::Moved) {
            self.first = FirstSeen::Seen(now);
        }
    }

    /// Знают ли оба одно и то же. Равенство о приметах молчит.
    pub(super) fn is_same(self, other: Self) -> bool {
        (self.now, self.first) == (other.now, other.first)
    }

    /// Один и тот же файл видели двое, и один из них знает больше.
    pub(super) fn or(self, other: Self) -> Self {
        let is_unseen = matches!(self.first, FirstSeen::Never | FirstSeen::Moved);
        Self {
            now: self.now.or(other.now),
            first: if is_unseen { other.first } else { self.first },
        }
    }
}

impl PartialEq for KnownContent {
    fn eq(&self, _other: &Self) -> bool {
        // Старому проекту примету дописывают при первом взгляде на файл. «Несохранённым» он от этого не становится.
        true
    }
}
