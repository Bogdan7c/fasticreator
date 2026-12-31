//! Вопросы к рассказу: об операции, кадре, работе, ветке, подсистеме, времени, причинах и последствиях.
//! Ответ приходит страницами и говорит, чего в нём не хватает.
use crate::{
    entry::{Entry, IdText, Loss, Period, ProcessorTime},
    explain::SubsystemName,
    story::Story,
};
use serde::Serialize;
use std::{
    collections::{BTreeSet, HashSet},
    num::NonZeroUsize,
};
use trace::{EventId, Id, Level, Moment, Subsystem, VariantId};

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
    /// Только эта ветка: её версии и всё, что из них выросло. Дело, которое ни к какой ветке не привело, сюда не входит.
    pub branch: Option<VariantId>,
    /// Пусто — любые.
    pub subsystems: Vec<Subsystem>,
    /// Имена меток. Пусто — любые.
    pub names: Vec<String>,
    pub during: Period,
    /// До какой подробности нужна уверенность: о записях глубже неё полнота ответа не говорит ничего. Причины
    /// и последствия требуют рабочей телеметрии, а названная метка — своего уровня, даже если здесь меньше.
    pub depth: Level,
    pub page: Page,
}

impl Query {
    /// Всё подряд: дальше условия добавляют полями.
    pub const fn everything(page: Page) -> Self {
        Self {
            scope: Scope::Everything,
            branch: None,
            subsystems: Vec::new(),
            names: Vec::new(),
            during: Period::ALWAYS,
            depth: Level::Events,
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
    /// Подсистемы, которые хотя бы часть этого времени не записывали того, о чём спросили.
    pub blind: Vec<SubsystemName>,
    /// Записи, в которые поместились не все предметы и причины: среди пропавших мог быть и нужный.
    pub cut: Vec<IdText>,
    /// Доказано ли, что подошедших записей не глубже [`Query::depth`] больше не было. `false` — отсутствие
    /// записи ничего не значит.
    pub is_complete: bool,
}

impl Story {
    pub fn answer(&self, query: &Query) -> Answer<'_> {
        let scope = Reached::of(self, query.scope);
        let branch = query.branch.map(|branch| self.of_branch(branch));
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
                && branch.as_ref().is_none_or(|branch| branch.contains(entry))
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
        let blind = self.blind_for(query, covered.unwrap_or(query.during));
        let cut = self.cut_for(query.scope, &scope);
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
                && blind.is_empty()
                && cut.is_empty()
                && (query.during == Period::ALWAYS || covered == Some(query.during)),
            covered,
            losses,
            unknown: scope.unknown,
            blind,
            cut,
        }
    }

    /// Кто не записывал того, о чём спросили.
    fn blind_for(&self, query: &Query, during: Period) -> Vec<SubsystemName> {
        let is_asked = |subsystem: &Subsystem| {
            query.subsystems.is_empty() || query.subsystems.contains(subsystem)
        };
        let mut blind = BTreeSet::new();
        // Цепочка причин идёт через любые подсистемы, даже если показать просят не все.
        let is_of_causes = match query.scope {
            Scope::OriginsOf(_) | Scope::ConsequencesOf(_) => true,
            Scope::Everything | Scope::About(_) => query.branch.is_some(),
        };
        if is_of_causes {
            blind.extend(self.blind_below(query.depth.max(Level::Telemetry), during));
        }
        let of_asked = |level| {
            let below = self.blind_below(level, during);
            below.into_iter().filter(is_asked)
        };
        if query.names.is_empty() {
            blind.extend(of_asked(query.depth));
        }
        for name in &query.names {
            let mut entries = self.entries().iter();
            // Ни одной такой записи нет — неизвестно и то, на каком уровне её пишут.
            match entries.find(|entry| entry.name() == name) {
                None => blind.extend(of_asked(Level::Trace)),
                Some(entry) => {
                    let below = self.blind_below(entry.kind.level, during);
                    let own = |subsystem: &Subsystem| entry.kind.subsystem == Some(*subsystem);
                    blind.extend(below.into_iter().filter(own));
                }
            }
        }
        blind.into_iter().map(SubsystemName).collect()
    }

    /// Записи, чьи пропавшие номера могли бы изменить ответ.
    fn cut_for(&self, scope: Scope, reached: &Reached) -> Vec<IdText> {
        let cut = self.entries().iter().filter(|entry| entry.misses_links());
        let matters = cut.filter(|entry| match scope {
            // Всем подряд номера не нужны.
            Scope::Everything => false,
            // Назад по причинам ведут только сами дошедшие записи.
            Scope::OriginsOf(_) => reached.contains(entry),
            // А «не сказано, о ком ещё» и «из-за кого ещё» задевает любого.
            Scope::About(_) | Scope::ConsequencesOf(_) => true,
        });
        matters.map(|entry| IdText(event_id(entry.id))).collect()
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

    /// Записи ветки: о каждой её версии и обо всём, что из этих версий выросло.
    fn of_branch(&self, branch: VariantId) -> Reached {
        let versions = self.graph().events(branch).iter();
        let versions = versions.filter_map(|event| self.entry(*event));
        let mut ids = HashSet::from([Id::Variant(branch)]);
        for version in versions.flat_map(Entry::subjects) {
            // Операция, из-за которой версия вышла, могла задеть и другую ветку: её последствий здесь не ищут.
            if matches!(version, Id::Revision(_)) && ids.insert(version) {
                ids.extend(self.followed(version));
            }
        }
        Reached {
            ids: Some(ids),
            unknown: Vec::new(),
        }
    }

    /// Всё, что выросло из него. За записью идёт и то, о чём она: медленное чтение ради работы 7 задевает
    /// всех, кто ждал работу 7.
    pub(crate) fn followed(&self, by: Id) -> Vec<Id> {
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
