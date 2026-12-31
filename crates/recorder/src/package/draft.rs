//! Черновик пакета: состав и цена до записи. Здесь человек решает, что отдать.
use super::{
    Evidence, Limit, Missing, PieceKind, Sensitivity, Size, WhyMissing,
    limits::limits,
    manifest::{Fact, Hidden, Incident},
};
use crate::{
    block::{BlockKind, SIGNATURE, sealed},
    captures::{CaptureNote, Captured},
    chapter::ChapterWriter,
    entry::{IdText, Period},
    history,
    settings::Package as PackageSettings,
    story::Story,
};
use serde::Serialize;
use std::{collections::BTreeSet, io, sync::Arc};
use trace::Moment;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct ItemId(pub usize);

/// Строка состава.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    pub id: ItemId,
    pub kind: PieceKind,
    pub title: String,
    pub format: String,
    /// Пусто — вид содержимого не назван: сам такой кусок в пакет не входит.
    pub sensitivity: BTreeSet<Sensitivity>,
    pub size: Size,
    pub is_included: bool,
}

impl Item {
    /// Пустое множество входит в любое, поэтому неназванное проверяется отдельно.
    fn may_be_shared(&self, share: &BTreeSet<Sensitivity>) -> bool {
        !self.sensitivity.is_empty() && self.sensitivity.is_subset(share)
    }
}

/// Цена выбранного.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Total {
    /// Сумма известных размеров.
    pub bytes: u64,
    /// Кусков, размер которых заранее неизвестен.
    pub unmeasured: usize,
}

/// Откуда взять содержимое.
pub(super) enum Content {
    Ready(Arc<[u8]>),
    /// Захваченный кусок вместе с описанием: без него байты не прочесть.
    Captured(Arc<[u8]>, Box<CaptureNote>),
    /// Сведения едут в самой описи.
    Facts(Vec<Fact>),
    /// Попросить у порта свидетельств по ключу.
    Asked(String),
}

pub(super) struct Piece {
    pub item: Item,
    pub content: Content,
    pub extension: String,
}

/// Пакет, который ещё никуда не записан. Состав не меняется, даже если запись в кольца идёт дальше.
pub struct Draft {
    pub(super) evidence: Arc<dyn Evidence>,
    pub(super) incident: Incident,
    pub(super) limit_bytes: u64,
    pub(super) pieces: Vec<Piece>,
    missing: Vec<Missing>,
    story: Story,
}

/// Об этих кусках пакет обязан сказать: либо они есть, либо почему их нет.
const EXPECTED: &[PieceKind] = &[
    PieceKind::Build,
    PieceKind::System,
    PieceKind::Driver,
    PieceKind::Tools,
    PieceKind::Document,
    PieceKind::Settings,
    PieceKind::Seeds,
    PieceKind::Inputs,
    PieceKind::Records,
    PieceKind::Causes,
    PieceKind::Frame,
    PieceKind::Buffer,
    PieceKind::Sound,
    PieceKind::Log,
];

impl Draft {
    /// Готовит состав. На диск не пишет ничего; у свидетельств спрашивает только список, а не содержимое.
    pub fn new(
        story: Story,
        captured: Vec<Captured>,
        evidence: Arc<dyn Evidence>,
        settings: &PackageSettings,
    ) -> io::Result<Self> {
        let mut draft = Self {
            incident: Incident {
                fired: story.fired().to_vec(),
                period: story.period(),
                started_unix_ms: story
                    .period()
                    .and_then(|period| story.unix_milliseconds(period.from)),
                levels: story
                    .period()
                    .map(|period| history::throughout(story.levels(), period)),
            },
            limit_bytes: settings.limit_bytes,
            pieces: Vec::new(),
            missing: Vec::new(),
            evidence,
            story,
        };
        draft.add_records(settings.compression)?;
        draft.add_facts();
        for piece in captured {
            let size = Size::Exactly(piece.content.len() as u64);
            draft.add(
                Item {
                    id: ItemId(0),
                    kind: piece.note.point.piece(),
                    title: piece.title,
                    format: piece.note.to_string(),
                    sensitivity: piece.note.point.sensitivity(),
                    size,
                    is_included: false,
                },
                Content::Captured(piece.content, Box::new(piece.note)),
                "bin",
            );
        }
        let period = draft.story.period().unwrap_or(Period::ALWAYS);
        for offer in draft.evidence.offers(period) {
            draft.add(
                Item {
                    id: ItemId(0),
                    kind: offer.kind,
                    title: offer.title,
                    format: offer.format,
                    sensitivity: offer.sensitivity,
                    size: offer.size,
                    is_included: false,
                },
                Content::Asked(offer.key),
                &offer.extension,
            );
        }
        draft.name_missing();
        for piece in &mut draft.pieces {
            piece.item.is_included = piece.item.may_be_shared(&settings.share);
        }
        Ok(draft)
    }

    /// Состав: и то, что войдёт, и то, что выключено.
    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.pieces.iter().map(|piece| &piece.item)
    }

    /// Описание захваченного куска: по нему окно назовёт его человеку подробнее, чем в описи. `None` — кусок не захвачен.
    pub fn captured(&self, id: ItemId) -> Option<&CaptureNote> {
        match &self.pieces.get(id.0)?.content {
            Content::Captured(_, note) => Some(note),
            _ => None,
        }
    }

    /// Решает судьбу одного куска. `false` — такого нет.
    pub fn set_included(&mut self, id: ItemId, choice: Choice) -> bool {
        let piece = self.pieces.get_mut(id.0);
        let is_found = piece.is_some();
        if let Some(piece) = piece {
            piece.item.is_included = choice == Choice::Include;
        }
        is_found
    }

    /// Убирает всё, где есть содержимое такого вида или где вид не назван: там может быть и оно.
    pub fn exclude_every(&mut self, sensitivity: Sensitivity) {
        for piece in &mut self.pieces {
            let named = &piece.item.sensitivity;
            if named.is_empty() || named.contains(&sensitivity) {
                piece.item.is_included = false;
            }
        }
    }

    pub fn total(&self) -> Total {
        let included = self.items().filter(|item| item.is_included);
        included.fold(Total::default(), |total, item| match item.size {
            Size::Exactly(bytes) | Size::AtMost(bytes) => Total {
                bytes: total.bytes.saturating_add(bytes),
                ..total
            },
            Size::Unknown => Total {
                unmeasured: total.unmeasured + 1,
                ..total
            },
        })
    }

    /// Больше пакет не бывает: такого и писать не начнут.
    pub fn limit_bytes(&self) -> u64 {
        self.limit_bytes
    }

    /// Чего в пакете не будет и почему. Скрытое по выбору человека сюда не входит.
    pub fn missing(&self) -> &[Missing] {
        &self.missing
    }

    /// Каких выводов такой состав не даст.
    pub fn limits(&self) -> Vec<Limit> {
        let included = self.items().filter(|item| item.is_included);
        let present: BTreeSet<PieceKind> = included.map(|item| item.kind).collect();
        let story = present.contains(&PieceKind::Records).then_some(&self.story);
        limits(&present, story)
    }

    pub fn story(&self) -> &Story {
        &self.story
    }

    pub(super) fn hidden(&self) -> Vec<Hidden> {
        let hidden = self.items().filter(|item| !item.is_included);
        let named = hidden.map(|item| Hidden {
            kind: item.kind,
            sensitivity: item.sensitivity.clone(),
        });
        named.collect()
    }

    fn add(&mut self, item: Item, content: Content, extension: &str) {
        let is_plain = |letter: &char| letter.is_ascii_alphanumeric();
        let extension: String = extension
            .chars()
            .filter(is_plain)
            .take(LONGEST_EXTENSION)
            .collect();
        self.pieces.push(Piece {
            item: Item {
                id: ItemId(self.pieces.len()),
                ..item
            },
            content,
            extension: if extension.is_empty() {
                "bin".to_owned()
            } else {
                extension
            },
        });
    }

    fn add_ready(&mut self, kind: PieceKind, format: &str, extension: &str, content: Vec<u8>) {
        self.add(
            Item {
                id: ItemId(0),
                kind,
                title: kind.name().to_owned(),
                format: format.to_owned(),
                sensitivity: BTreeSet::from([Sensitivity::Technical]),
                size: Size::Exactly(content.len() as u64),
                is_included: false,
            },
            Content::Ready(content.into()),
            extension,
        );
    }

    fn add_records(&mut self, compression: u32) -> io::Result<()> {
        if self.story.period().is_none() {
            return Ok(());
        }
        let journal = journal_file(&self.story, compression)?;
        self.add_ready(
            PieceKind::Records,
            "Fasticreator journal",
            "fcjournal",
            journal,
        );
        let mut links: Vec<_> = self.story.graph().links().collect();
        links.sort_unstable();
        let links = links.into_iter().map(|(cause, effect)| CauseLink {
            cause: IdText(cause),
            effect: IdText(effect),
        });
        let causes = serde_json::to_vec(&links.collect::<Vec<_>>())?;
        self.add_ready(PieceKind::Causes, "JSON", "json", causes);
        Ok(())
    }

    fn add_facts(&mut self) {
        let facts = self.evidence.facts();
        for kind in PieceKind::ALL {
            let own = facts.iter().filter(|fact| fact.kind == *kind);
            let own: Vec<Fact> = own.cloned().collect();
            if own.is_empty() {
                continue;
            }
            let bytes = own
                .iter()
                .map(|fact| fact.name.len() + fact.value.len())
                .sum::<usize>();
            let sensitivity = match kind {
                PieceKind::System | PieceKind::Driver | PieceKind::Tools => {
                    Sensitivity::SystemDetails
                }
                PieceKind::Settings => Sensitivity::Settings,
                _ => Sensitivity::Technical,
            };
            self.add(
                Item {
                    id: ItemId(0),
                    kind: *kind,
                    title: kind.name().to_owned(),
                    format: "manifest".to_owned(),
                    sensitivity: BTreeSet::from([sensitivity]),
                    size: Size::Exactly(bytes as u64),
                    is_included: false,
                },
                Content::Facts(own),
                "",
            );
        }
    }

    fn name_missing(&mut self) {
        let offered: BTreeSet<PieceKind> = self.items().map(|item| item.kind).collect();
        self.missing = self.evidence.missing();
        for kind in EXPECTED {
            let is_named = self.missing.iter().any(|missing| missing.kind == *kind);
            if !is_named && !offered.contains(kind) {
                self.missing.push(Missing {
                    kind: *kind,
                    why: match kind {
                        PieceKind::Frame | PieceKind::Buffer | PieceKind::Sound => {
                            WhyMissing::NotCaptured
                        }
                        PieceKind::Records | PieceKind::Causes => WhyMissing::NotRecorded,
                        _ => WhyMissing::NotProvided,
                    },
                });
            }
        }
    }
}

/// Что делать с куском.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Include,
    Exclude,
}

/// Расширение нужно лишь для того, чтобы файл открылся привычной программой.
const LONGEST_EXTENSION: usize = 10;

#[derive(Serialize)]
struct CauseLink {
    cause: IdText,
    effect: IdText,
}

/// Глава пакета такого размера: испорченная не утащит за собой остальные. На содержание не влияет.
const CHAPTER_BYTES: usize = 256 << 10;

/// Рассказ в том же виде, в каком журнал лежит на диске: читает их один и тот же код. Начинается он иначе, чтобы рекордер не принял копию за
/// свой файл.
fn journal_file(story: &Story, compression: u32) -> io::Result<Vec<u8>> {
    let mut file = SIGNATURE.to_vec();
    if let Some(opening) = story.opening() {
        file.extend(sealed(BlockKind::Copied, &opening.encoded(), 0)?);
    }
    let whole = story.period().unwrap_or(Period::ALWAYS);
    let clocks: Vec<_> = story.clocks().cloned().collect();
    let mut chapter = ChapterWriter::default();
    let losses = story.losses().iter().cloned();
    losses.for_each(|loss| chapter.lose(loss));
    story.fired().iter().for_each(|fired| chapter.fire(*fired));
    let mut put = |chapter: &mut ChapterWriter, period: Period| -> io::Result<()> {
        let levels = history::throughout(story.levels(), period);
        // Сверки часов нужны любой главе, поэтому лежат в каждой.
        let content = chapter.finish(period, &levels, &clocks);
        file.extend(sealed(BlockKind::Chapter, &content, compression)?);
        Ok(())
    };
    // Уровни у главы одни на всю, поэтому на смене уровней начинается новая.
    let mut changes: Vec<Moment> = story
        .levels()
        .iter()
        .map(|(period, _)| period.from)
        .collect();
    changes.sort_unstable();
    let mut changes = changes
        .into_iter()
        .filter(|at| *at > whole.from && *at < whole.to)
        .peekable();
    let mut from = whole.from;
    for entry in story.entries() {
        while let Some(change) = changes.next_if(|change| *change <= entry.written) {
            let to = history::just_before(change);
            put(&mut chapter, Period { from, to })?;
            from = change;
        }
        chapter.add(entry);
        if chapter.bytes() >= CHAPTER_BYTES {
            let to = entry.written;
            put(&mut chapter, Period { from, to })?;
            from = to;
        }
    }
    for change in changes {
        let to = history::just_before(change);
        put(&mut chapter, Period { from, to })?;
        from = change;
    }
    let to = whole.to;
    put(&mut chapter, Period { from, to })?;
    file.extend(sealed(BlockKind::Closing, &[], 0)?);
    Ok(file)
}
