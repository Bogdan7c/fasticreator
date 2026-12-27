//! Закреплённые фрагменты: интервалы вокруг событий, которые не вытесняются, пока их не освободят.
use crate::{
    entry::Period,
    forms::named_kinds,
    history::LevelHistory,
    settings::{Levels, Settings},
    story::Story,
    trigger::{Fired, TriggerKind},
};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};
use trace::{Capture, Moment, Recorder, Snapshot, Window};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FragmentId(pub u64);

named_kinds! {
    pub enum FragmentState {
        /// Время после события ещё идёт.
        Collecting = "collecting",
        Ready = "ready",
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FragmentInfo {
    pub id: FragmentId,
    pub fired: Fired,
    pub period: Period,
    pub state: FragmentState,
    /// Сколько ещё раз триггеры сработали внутри этого фрагмента или сразу за ним.
    pub repeats: u64,
    /// `None` — фрагмент держит только файлы на диске.
    pub in_memory: Option<FragmentMemory>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FragmentMemory {
    pub records: usize,
    pub bytes: u64,
}

named_kinds! {
    /// Почему фрагмент не закреплён.
    pub enum PinRefused {
        /// Память под фрагменты занята прежними: их надо освободить.
        MemoryIsPinned = "memory_is_pinned",
        /// Фрагментов уже столько, сколько разрешено.
        TooManyFragments = "too_many_fragments",
        /// Система не дала памяти.
        NoMemory = "no_memory",
        /// Выключены оба приёмника: закреплять нечего.
        RecordingIsOff = "recording_is_off",
    }
}

impl fmt::Display for PinRefused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::MemoryIsPinned => "память под фрагменты занята прежними",
            Self::TooManyFragments => "фрагментов уже столько, сколько разрешено",
            Self::NoMemory => "система не дала памяти под фрагмент",
            Self::RecordingIsOff => "запись выключена",
        })
    }
}

impl std::error::Error for PinRefused {}

/// Интервалы, которые нельзя удалять ни с диска, ни из захваченного.
#[derive(Clone, Default)]
pub(crate) struct Holds(Arc<Mutex<Vec<(FragmentId, Period)>>>);

impl Holds {
    fn add(&self, id: FragmentId, period: Period) {
        self.list().push((id, period));
    }

    fn release(&self, id: FragmentId) {
        self.list().retain(|(held, _)| *held != id);
    }

    pub fn covers(&self, period: Period) -> bool {
        self.list().iter().any(|(_, held)| held.overlaps(period))
    }

    /// Под замком только правят список: упавший поток не мог оставить его испорченным.
    fn list(&self) -> MutexGuard<'_, Vec<(FragmentId, Period)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

enum Body {
    Collecting(Box<Capture>),
    Ready(Arc<Snapshot>),
    /// Память выключена: фрагмент хранят файлы журнала.
    OnDisk,
}

struct Fragment {
    id: FragmentId,
    fired: Fired,
    period: Period,
    repeats: u64,
    /// Чего приёмник в памяти просил, когда фрагмент закрепляли.
    levels: Levels,
    /// Столько памяти за ним числится.
    bytes: u64,
    body: Body,
}

/// Что вышло из срабатывания.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    Pinned(FragmentId),
    /// Уже есть свежий фрагмент о том же: срабатывание посчитано в нём.
    Repeated(FragmentId),
    Refused(PinRefused),
}

pub(crate) struct Shelf {
    fragments: Vec<Fragment>,
    next: u64,
    pub holds: Holds,
    pub refused: u64,
    pub last_refusal: Option<PinRefused>,
}

impl Shelf {
    pub fn new(holds: Holds) -> Self {
        Self {
            fragments: Vec::new(),
            next: 1,
            holds,
            refused: 0,
            last_refusal: None,
        }
    }

    /// `repeats` — сколько ещё таких же сработало вместе с ним.
    pub fn fire(
        &mut self,
        fired: Fired,
        repeats: u64,
        recorder: &Recorder,
        settings: &Settings,
    ) -> Outcome {
        let triggers = &settings.triggers;
        if let Some(earlier) = self.repeated_in(fired, triggers.pause) {
            earlier.repeats += repeats + 1;
            return Outcome::Repeated(earlier.id);
        }
        let window = Window {
            before: triggers.before,
            after: triggers.after,
        };
        match self.pin(fired, window, recorder, settings) {
            Ok(id) => {
                if let Some(pinned) = self.fragments.last_mut() {
                    pinned.repeats = repeats;
                }
                Outcome::Pinned(id)
            }
            Err(refusal) => {
                self.refused += 1;
                self.last_refusal = Some(refusal);
                Outcome::Refused(refusal)
            }
        }
    }

    /// Фрагмент, который уже рассказывает об этом. Просьба человека всегда получает свой.
    fn repeated_in(&mut self, fired: Fired, pause: Duration) -> Option<&mut Fragment> {
        if fired.kind == TriggerKind::Manual {
            return None;
        }
        self.fragments.iter_mut().rev().find(|fragment| {
            let is_inside = fragment.period.contains(fired.at);
            let is_soon_after = fragment.fired.kind == fired.kind
                && fired.at >= fragment.period.from
                && fired.at <= fragment.period.to + pause;
            is_inside || is_soon_after
        })
    }

    /// Прошлое забирается здесь же, до возврата: дальше его уже не вытеснить.
    pub fn pin(
        &mut self,
        fired: Fired,
        window: Window,
        recorder: &Recorder,
        settings: &Settings,
    ) -> Result<FragmentId, PinRefused> {
        if self.fragments.len() as u64 >= settings.triggers.most_fragments.into() {
            return Err(PinRefused::TooManyFragments);
        }
        let interval = window.around(fired.at);
        let bytes = settings.memory.fragment_bytes;
        let (body, bytes) = if settings.memory.enabled {
            if self.bytes().saturating_add(bytes) > settings.memory.pinned_bytes {
                return Err(PinRefused::MemoryIsPinned);
            }
            let budget = usize::try_from(bytes).map_err(|_| PinRefused::NoMemory)?;
            let capture = recorder.capture(interval, budget);
            let capture = capture.map_err(|_| PinRefused::NoMemory)?;
            (Body::Collecting(Box::new(capture)), bytes)
        } else if settings.disk.enabled {
            (Body::OnDisk, 0)
        } else {
            return Err(PinRefused::RecordingIsOff);
        };
        let id = FragmentId(self.next);
        self.next += 1;
        let period = Period {
            from: interval.from,
            to: interval.to,
        };
        self.holds.add(id, period);
        self.fragments.push(Fragment {
            id,
            fired,
            period,
            repeats: 0,
            levels: settings.memory.levels.clone(),
            bytes,
            body,
        });
        Ok(id)
    }

    /// Добирает время после события. Поток, застрявший посреди записи, ждут не дольше `patience`.
    pub fn collect(&mut self, now: Moment, patience: Duration) {
        for fragment in &mut self.fragments {
            let Body::Collecting(capture) = &mut fragment.body else {
                continue;
            };
            capture.collect();
            if !capture.is_finished() && now <= fragment.period.to + patience {
                continue;
            }
            // Пустое место здесь стоит, только пока снимок собирают: оно не видно никому.
            if let Body::Collecting(capture) = std::mem::replace(&mut fragment.body, Body::OnDisk) {
                let mut snapshot = capture.finish();
                snapshot.release_spare_memory();
                fragment.bytes = (snapshot.len() * Snapshot::BYTES_PER_RECORD) as u64;
                fragment.body = Body::Ready(Arc::new(snapshot));
            }
        }
    }

    pub fn is_collecting(&self) -> bool {
        let mut fragments = self.fragments.iter();
        fragments.any(|fragment| matches!(fragment.body, Body::Collecting(_)))
    }

    pub fn bytes(&self) -> u64 {
        self.fragments.iter().map(|fragment| fragment.bytes).sum()
    }

    pub fn release(&mut self, id: FragmentId) -> bool {
        let before = self.fragments.len();
        self.fragments.retain(|fragment| fragment.id != id);
        self.holds.release(id);
        self.fragments.len() < before
    }

    pub fn infos(&self, now: Moment) -> Vec<FragmentInfo> {
        self.fragments
            .iter()
            .map(|fragment| fragment.info(now))
            .collect()
    }

    /// Готовый снимок. Рассказ по нему строит уже спросивший, не держа рекордер.
    pub fn ready(&self, id: FragmentId) -> Result<ReadyFragment, FragmentNotReady> {
        let mut fragments = self.fragments.iter();
        let fragment = fragments
            .find(|fragment| fragment.id == id)
            .ok_or(FragmentNotReady::Unknown)?;
        match &fragment.body {
            Body::Collecting(_) => Err(FragmentNotReady::StillCollecting),
            Body::OnDisk => Err(FragmentNotReady::OnDiskOnly(fragment.period)),
            Body::Ready(snapshot) => Ok(ReadyFragment {
                snapshot: snapshot.clone(),
                levels: fragment.levels.clone(),
                fired: fragment.fired,
            }),
        }
    }
}

impl Fragment {
    fn info(&self, now: Moment) -> FragmentInfo {
        let is_collecting = match &self.body {
            Body::Collecting(_) => true,
            Body::Ready(_) => false,
            Body::OnDisk => now < self.period.to,
        };
        FragmentInfo {
            id: self.id,
            fired: self.fired,
            period: self.period,
            state: if is_collecting {
                FragmentState::Collecting
            } else {
                FragmentState::Ready
            },
            repeats: self.repeats,
            in_memory: match &self.body {
                Body::Collecting(_) => Some(FragmentMemory {
                    records: 0,
                    bytes: self.bytes,
                }),
                Body::Ready(snapshot) => Some(FragmentMemory {
                    records: snapshot.len(),
                    bytes: self.bytes,
                }),
                Body::OnDisk => None,
            },
        }
    }
}

pub(crate) struct ReadyFragment {
    snapshot: Arc<Snapshot>,
    levels: Levels,
    fired: Fired,
}

impl ReadyFragment {
    pub fn story(&self, history: &LevelHistory) -> Story {
        let mut story = Story::of_snapshot(&self.snapshot, &self.levels, history);
        story.fired.push(self.fired);
        story
    }
}

/// Почему фрагмент сейчас не прочитать.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FragmentNotReady {
    /// Такого нет: не было или уже освобождён.
    Unknown,
    /// Время после события ещё идёт.
    StillCollecting,
    /// Память была выключена: за это время читают журнал на диске.
    OnDiskOnly(Period),
}

impl fmt::Display for FragmentNotReady {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Unknown => "такого фрагмента нет",
            Self::StillCollecting => "фрагмент ещё собирается",
            Self::OnDiskOnly(_) => "фрагмент лежит только в журнале на диске",
        })
    }
}

impl std::error::Error for FragmentNotReady {}
