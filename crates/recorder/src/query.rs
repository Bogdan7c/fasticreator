//! Вопросы к рассказу: об операции, кадре, работе, ветке, подсистеме, времени, причинах и последствиях.
//! Ответ приходит страницами и говорит, чего в нём не хватает.
use crate::{
    entry::{Entry, IdText, Loss, Period, ProcessorTime},
    story::Story,
};
use serde::Serialize;
use std::{collections::HashSet, num::NonZeroUsize};
use trace::{EventId, Id, Moment, Subsystem};

/// Кого касаются записи.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Everything,
    /// Записи прямо о нём.
    About(Id),
    /// Он сам и всё, из-за чего он появился.
    OriginsOf(Id),
    /// Он сам и всё, что из него выросло.
    ConsequencesOf(Id),
}

/// С какого места продолжать. Место названо самой записью, поэтому годится и для рассказа, прочитанного
/// заново: вытесненное с начала его не сдвигает.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, serde::Deserialize,
)]
pub struct Place {
    #[serde(rename = "written_ns", with = "crate::forms::moment")]
    written: Moment,
    event: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    /// `None` — с начала.
    pub after: Option<Place>,
    pub limit: NonZeroUsize,
}

impl Page {
    pub const fn first(limit: NonZeroUsize) -> Self {
        Self { after: None, limit }
    }
}

/// Условия складываются: запись обязана подойти под каждое.
#[derive(Clone, Debug)]
pub struct Query {
    pub scope: Scope,
    /// Пусто — любые.
    pub subsystems: Vec<Subsystem>,
    /// Имена меток. Пусто — любые.
    pub names: Vec<String>,
    pub during: Period,
    pub page: Page,
}

impl Query {
    /// Всё подряд: дальше условия добавляют полями.
    pub const fn everything(page: Page) -> Self {
        Self {
            scope: Scope::Everything,
            subsystems: Vec::new(),
            names: Vec::new(),
            during: Period::ALWAYS,
            page,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Row<'a> {
    pub entry: &'a Entry,
    /// Время события на часах процессора. `None` — часы устройства не сверяли.
    pub time: Option<ProcessorTime>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Answer<'a> {
    pub rows: Vec<Row<'a>>,
    /// `None` — страниц больше нет.
    pub next: Option<Place>,
    /// Сколько записей подошло на всех страницах.
    pub matched: usize,
    /// О каком времени ответ на самом деле: рассказ бывает короче вопроса.
    pub covered: Option<Period>,
    /// Потери, которые могли задеть это время.
    pub losses: Vec<&'a Loss>,
    /// Наибольшая погрешность времени среди строк страницы.
    pub clock_error_ns: u64,
    /// Сколько строк страницы пришло с часов, которых никто не сверял.
    pub untimed: usize,
    /// Причины или следствия, на которые записи ссылаются, а рассказать о них нечего.
    pub unknown: Vec<IdText>,
    /// Доказано ли, что подошедших записей больше не было. `false` — отсутствие записи ничего не значит.
    pub is_complete: bool,
}

impl Story {
    pub fn answer(&self, query: &Query) -> Answer<'_> {
        let scope = Reached::of(self, query.scope);
        let is_asked = |entry: &&Entry| {
            let subsystem = entry.kind.subsystem;
            let is_of_subsystem = query.subsystems.is_empty()
                || subsystem.is_some_and(|subsystem| query.subsystems.contains(&subsystem));
            let is_named =
                query.names.is_empty() || query.names.iter().any(|name| name == entry.name());
            is_of_subsystem
                && is_named
                && query.during.contains(entry.written)
                && scope.contains(entry)
        };
        let matching = self.entries().iter().filter(is_asked);
        let matched = matching.clone().count();
        let after = query.page.after;
        let mut waiting = matching.filter(|entry| after.is_none_or(|after| place(entry) > after));
        let limit = query.page.limit.get();
        let page: Vec<&Entry> = waiting.by_ref().take(limit).collect();
        let next = match (page.last(), waiting.next()) {
            (Some(last), Some(_)) => Some(place(last)),
            _ => None,
        };
        let rows: Vec<Row> = page
            .into_iter()
            .map(|entry| Row {
                entry,
                time: self.on_processor(entry.at),
            })
            .collect();
        let losses = self.losses().iter();
        let losses: Vec<&Loss> = losses
            .filter(|loss| loss.during.overlaps(query.during))
            .collect();
        let covered = self
            .period()
            .filter(|period| period.overlaps(query.during))
            .map(|period| Period {
                from: period.from.max(query.during.from),
                to: period.to.min(query.during.to),
            });
        Answer {
            next,
            matched,
            clock_error_ns: rows
                .iter()
                .filter_map(|row| row.time)
                .map(|time| time.error_ns)
                .max()
                .unwrap_or(0),
            untimed: rows.iter().filter(|row| row.time.is_none()).count(),
            rows,
            is_complete: losses.is_empty()
                && scope.unknown.is_empty()
                && (query.during == Period::ALWAYS || covered == Some(query.during)),
            covered,
            losses,
            unknown: scope.unknown,
        }
    }

    /// Он сам и всё, из-за чего он появился, ближнее раньше дальнего.
    pub fn origins(&self, of: impl Into<Id>) -> Vec<Id> {
        self.graph().origins(of)
    }

    /// Кадры, до которых дошло последствие.
    pub fn touched_frames(&self, by: impl Into<Id>) -> Vec<trace::FrameId> {
        let mut frames: Vec<_> = self
            .followed(by.into())
            .into_iter()
            .filter_map(|id| match id {
                Id::Frame(frame) => Some(frame),
                _ => None,
            })
            .collect();
        frames.sort_unstable();
        frames.dedup();
        frames
    }

    /// Всё, что выросло из него. За записью идёт и то, о чём она: медленное чтение ради работы 7 задевает
    /// всех, кто ждал работу 7.
    fn followed(&self, by: Id) -> Vec<Id> {
        let mut starts = vec![by];
        if let Id::Event(event) = by
            && let Some(entry) = self.entry(event)
        {
            starts.extend(entry.subjects());
        }
        let graph = self.graph();
        let further = starts.iter().flat_map(|start| graph.consequences(*start));
        let further: Vec<Id> = further.collect();
        starts.into_iter().chain(further).collect()
    }
}

fn place(entry: &Entry) -> Place {
    Place {
        written: entry.written,
        event: entry.id.number(),
    }
}

/// До кого дотянулся вопрос.
struct Reached {
    /// `None` — подходит каждый.
    ids: Option<HashSet<Id>>,
    unknown: Vec<IdText>,
}

impl Reached {
    fn of(story: &Story, scope: Scope) -> Self {
        let ids: Vec<Id> = match scope {
            Scope::Everything => {
                return Self {
                    ids: None,
                    unknown: Vec::new(),
                };
            }
            Scope::About(id) => vec![id],
            Scope::OriginsOf(id) => std::iter::once(id).chain(story.origins(id)).collect(),
            Scope::ConsequencesOf(id) => story.followed(id),
        };
        let graph = story.graph();
        let is_silent = |id: &&Id| match id {
            Id::Event(event) => story.entry(*event).is_none(),
            _ => graph.events(**id).is_empty(),
        };
        let mut unknown: Vec<IdText> = ids.iter().filter(is_silent).copied().map(IdText).collect();
        unknown.sort_unstable();
        unknown.dedup();
        Self {
            unknown,
            ids: Some(ids.into_iter().collect()),
        }
    }

    fn contains(&self, entry: &Entry) -> bool {
        let Some(ids) = &self.ids else {
            return true;
        };
        ids.contains(&event_id(entry.id)) || entry.subjects().any(|id| ids.contains(&id))
    }
}

fn event_id(event: EventId) -> Id {
    event.into()
}
