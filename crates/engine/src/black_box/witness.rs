//! Чёрный ящик глазами клиента ядра: состояние, происшествия, записи журнала и объяснение.
//!
//! Свидетель рекордера не держит: программа закрывается, не дожидаясь чужих вопросов. Своей копии журнала у него тоже нет —
//! каждый ответ собирают из колец памяти тогда, когда его просят.
use super::{
    BlackBox, CaptureStatus, CaptureWish, Captures, IncidentState, ReportDraft,
    desk::ReportRefusal,
    incident::{Cause, Happening, Told},
    papers::Papers,
    signals, state_of,
};
use recorder::{
    Cancel, Captured, Fired, FlightRecorder, FragmentId, FragmentInfo, FragmentNotReady, Page,
    Period, PinRefused, Place, Query, Scope, Status, Story,
};
use serde::{Serialize, Serializer};
use std::{
    collections::HashMap,
    num::NonZeroUsize,
    sync::{Arc, Mutex, PoisonError, Weak},
    time::Duration,
};
use trace::{Id, Level, Recorder, Subsystem, VariantId};

/// Почему ответа нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// Рекордер не работает или память выключена.
    IsOff,
    /// Такого происшествия нет: не было или его уже вытеснили.
    NoSuchIncident,
    /// Время после беды ещё идёт.
    StillRecording,
    /// За это время записи остались только в файлах на диске.
    OnDiskOnly,
}

impl From<FragmentNotReady> for NoAnswer {
    fn from(why: FragmentNotReady) -> Self {
        match why {
            FragmentNotReady::Unknown => Self::NoSuchIncident,
            FragmentNotReady::StillCollecting => Self::StillRecording,
            FragmentNotReady::OnDiskOnly(_) => Self::OnDiskOnly,
        }
    }
}

/// О каком времени спрашивают.
#[derive(Clone, Copy, Debug)]
pub enum When {
    Last(Duration),
    /// Вокруг этой беды.
    Around(FragmentId),
}

/// Какие записи нужны. Условия складываются.
#[derive(Clone, Debug)]
pub struct JournalQuestion {
    pub when: When,
    pub scope: Scope,
    /// Только записи этой ветки проекта.
    pub branch: Option<u64>,
    /// Только этот промежуток на часах журнала.
    pub during: Period,
    pub subsystems: Vec<Subsystem>,
    pub names: Vec<String>,
    pub depth: Level,
    pub after: Option<Place>,
    pub most: NonZeroUsize,
}

/// Происшествие для чужой программы: то же, что в списке окна, постоянными именами.
#[derive(Clone, Debug, Serialize)]
pub struct ToldIncident {
    pub id: FragmentId,
    #[serde(rename = "ago_ms", serialize_with = "milliseconds")]
    pub ago: Duration,
    pub repeats: u64,
    pub state: IncidentState,
    pub happening: Happening,
    pub cause: Cause,
    pub has_gaps: bool,
}

#[derive(Clone, Default)]
pub struct Witness {
    live: Option<Live>,
}

#[derive(Clone)]
struct Live {
    flight: Weak<FlightRecorder>,
    journal: Recorder,
    /// Разобранные происшествия: рассказ о законченном не меняется, и читать его второй раз незачем.
    told: Arc<Mutex<HashMap<FragmentId, Told>>>,
    captures: Captures,
    papers: Papers,
}

/// С чего начинается текст отчёта, который попросила программа.
const REPORT_TITLE: &str = "A report asked for by a program";

impl BlackBox {
    /// Тот, кто отвечает клиентам ядра. У чёрного ящика, который не завёлся, он на всё отвечает [`NoAnswer::IsOff`].
    pub fn witness(&self) -> Witness {
        let live = self.live.as_ref().map(|live| Live {
            flight: Arc::downgrade(&live.flight),
            journal: live.journal.clone(),
            told: Arc::default(),
            captures: live.captures.clone(),
            papers: self.papers.clone(),
        });
        Witness { live }
    }
}

impl Witness {
    fn open(&self) -> Result<(&Live, Arc<FlightRecorder>), NoAnswer> {
        let live = self.live.as_ref().ok_or(NoAnswer::IsOff)?;
        let flight = live.flight.upgrade().ok_or(NoAnswer::IsOff)?;
        Ok((live, flight))
    }

    pub fn is_on(&self) -> bool {
        self.open().is_ok()
    }

    pub fn status(&self) -> Result<Status, NoAnswer> {
        Ok(self.open()?.1.status())
    }

    /// Происшествия, новые сверху.
    pub fn incidents(&self) -> Result<Vec<ToldIncident>, NoAnswer> {
        let (live, flight) = self.open()?;
        let mut fragments = flight.status().fragments;
        fragments.sort_by_key(|fragment| std::cmp::Reverse((fragment.fired.at, fragment.id)));
        let mut told = live.told.lock().unwrap_or_else(PoisonError::into_inner);
        told.retain(|id, _| fragments.iter().any(|fragment| fragment.id == *id));
        let now = live.journal.now();
        let incidents = fragments.iter().map(|fragment| {
            let state = state_of(fragment);
            let known = told.get(&fragment.id).copied().or_else(|| {
                let read = (state == IncidentState::Ready).then(|| read(&flight, fragment));
                told.extend(read.flatten().map(|read| (fragment.id, read)));
                read.flatten()
            });
            let known = known.unwrap_or_else(|| Told::only(fragment.fired.kind));
            ToldIncident {
                id: fragment.id,
                ago: now.since(fragment.fired.at).unwrap_or_default(),
                repeats: fragment.repeats,
                state,
                happening: known.happening,
                cause: known.cause,
                has_gaps: known.has_gaps,
            }
        });
        Ok(incidents.collect())
    }

    /// Рассказ об этом времени. Вопросы к нему задают [`Story::answer`] и [`Story::explain`].
    pub fn story(&self, when: When) -> Result<Story, NoAnswer> {
        let (_, flight) = self.open()?;
        match when {
            When::Last(length) => flight.remembered(length).map_err(|_| NoAnswer::IsOff),
            When::Around(incident) => Ok(flight.fragment(incident)?),
        }
    }

    /// Видеокарта, на которой рисуют для клиентов: окна, которое назвало бы её раньше, у службы нет.
    pub fn describe_card(&self, card: &gpu::Gpu) {
        if let Some(live) = &self.live {
            live.papers.know_card(card.into());
        }
    }

    /// Состав отчёта о происшествии. Читает входные файлы проекта, поэтому зовут её из своего потока.
    pub fn prepare_report(&self, incident: FragmentId) -> Result<ReportDraft, NoAnswer> {
        self.fired(incident)?;
        let (live, flight) = self.open()?;
        let whole = (&*flight, &live.papers);
        // Рассказ теми же словами, что на странице, пишет окно: здесь его заменяют записи и сведения.
        let draft = ReportDraft::prepare(whole, incident, REPORT_TITLE.to_owned(), &Cancel::new());
        draft.map_err(|refusal| match refusal {
            ReportRefusal::Unavailable(why) => why.into(),
            why => {
                eprintln!("black box: черновик отчёта не собрался: {why:?}");
                NoAnswer::NoSuchIncident
            }
        })
    }

    /// Глубокий захват: что снимать в кадрах, которые здесь рисуют. Не ведёт записей — ничего.
    pub fn captures(&self) -> Captures {
        let live = self.live.as_ref();
        live.map(|live| live.captures.clone()).unwrap_or_default()
    }

    /// Снимает ближайшие кадры и отвечает номером происшествия.
    pub fn capture(&self, wish: &CaptureWish) -> Result<FragmentId, PinRefused> {
        self.captures().ask(wish)
    }

    pub fn capture_status(&self) -> Result<CaptureStatus, NoAnswer> {
        Ok(self.open()?.0.captures.status())
    }

    /// Что снято ради этого происшествия, в порядке съёмки.
    pub fn captured(&self, incident: FragmentId) -> Result<Vec<Captured>, NoAnswer> {
        self.fired(incident)?;
        Ok(self.open()?.1.captured(incident))
    }

    /// Что закрепило это происшествие.
    pub fn fired(&self, incident: FragmentId) -> Result<Fired, NoAnswer> {
        let fragments = self.status()?.fragments;
        let own = fragments.iter().find(|fragment| fragment.id == incident);
        own.map(|fragment| fragment.fired)
            .ok_or(NoAnswer::NoSuchIncident)
    }
}

impl JournalQuestion {
    pub fn query(&self) -> Query {
        Query {
            scope: self.scope,
            branch: self.branch.map(VariantId::new),
            subsystems: self.subsystems.clone(),
            names: self.names.clone(),
            during: self.during,
            depth: self.depth,
            page: Page {
                after: self.after,
                limit: self.most,
            },
        }
    }
}

/// О чём запись, закрепившая происшествие: с этого номера начинают искать причину.
pub fn subject_of(story: &Story, fired: Fired) -> Option<Id> {
    let mut entries = story.entries().iter();
    let trigger = entries.find(|entry| entry.written == fired.at)?;
    trigger.subjects().next()
}

fn read(flight: &FlightRecorder, fragment: &FragmentInfo) -> Option<Told> {
    let story = flight.fragment(fragment.id).ok()?;
    Some(Told::of(&story, fragment.fired, &signals::table()))
}

pub(super) fn milliseconds<To: Serializer>(length: &Duration, to: To) -> Result<To::Ok, To::Error> {
    to.serialize_f64(length.as_secs_f64() * 1e3)
}

pub(super) fn maybe_milliseconds<To: Serializer>(
    length: &Option<Duration>,
    to: To,
) -> Result<To::Ok, To::Error> {
    match length {
        Some(length) => milliseconds(length, to),
        None => to.serialize_none(),
    }
}
