//! Работа в руках исполнителя.
use super::{Errand, order::is_same_but_spared, own::Ending};
use crate::{
    ProjectTurn,
    bell::{Bell, Ear, Waker},
};
use protocol::{InputVersions, JobId, JobInput, JobLimits};
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

/// То, о чём реестр и исполнитель договариваются без замка.
#[derive(Debug, Default)]
pub(in crate::jobs) struct Signal {
    stop: AtomicBool,
    /// Исполнитель исчез, не сказав, чем кончилось: упал или вышел раньше срока.
    lost: AtomicBool,
    /// Сколько раз работа начинала и кончала ставить готовое на место; каждый вставший файл — это и конец, и начало. Нечётное — ставит прямо сейчас. Меняет его
    /// только реестр, под замком сессии: там же решают, что переезд завис.
    publishing: AtomicU64,
    /// Сколько раз исполнитель подал признак жизни.
    beats: AtomicU64,
    /// Чем она кончилась.
    ending: OnceLock<Ending>,
    /// Звонок этой работы: велено остановиться, или пришло то, чего она сама ждёт.
    bell: Bell,
}

impl Signal {
    /// Будит и того, кто спит посреди этой работы.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Release);
        self.bell.ring();
    }

    pub fn beats(&self) -> u64 {
        self.beats.load(Ordering::Relaxed)
    }

    pub fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Acquire)
    }

    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Acquire)
    }

    /// Начала или кончила ставить готовое на место.
    pub fn turn_publishing(&self) {
        self.publishing.fetch_add(1, Ordering::AcqRel);
    }

    /// Один файл встал на место, а за ним пошёл следующий.
    pub fn next_move(&self) {
        self.publishing.fetch_add(2, Ordering::AcqRel);
    }

    /// Что ставят на место прямо сейчас.
    pub fn moving(&self) -> Option<Moving> {
        let turns = self.publishing.load(Ordering::Acquire);
        (turns % 2 == 1).then_some(Moving(turns))
    }

    /// Кончается работа один раз.
    pub fn end(&self, ending: Ending) {
        let _ = self.ending.set(ending);
    }

    pub fn ending(&self) -> Option<&Ending> {
        self.ending.get()
    }
}

/// Одно готовое на пути к своему месту. Следующее — уже другое, хотя бы и у той же работы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moving(u64);

/// Велено ли остановиться. Копии можно раздать потокам одной работы.
///
/// Заводит его и заказчик, раньше, чем у работы появится номер: [`Session::begin_order`](crate::Session::begin_order). Передумать тогда можно в
/// любой миг, и «сначала закажу, потом отменю» не бывает: [`Session::recall_order`](crate::Session::recall_order).
#[derive(Clone, Debug, Default)]
pub struct StopFlag(pub(super) Arc<Signal>);

impl StopFlag {
    /// Одно чтение атомика: спрашивать можно на каждом шаге.
    pub fn is_raised(&self) -> bool {
        self.0.is_stopped()
    }

    /// Просьбу отозвали раньше, чем из неё вышла работа.
    pub(crate) fn raise(&self) {
        self.0.stop();
    }

    /// Что работа ставит на место прямо сейчас. Смотрителю: зависнуть можно и здесь, а терпения у него на каждый файл своё.
    pub fn moving(&self) -> Option<Moving> {
        self.0.moving()
    }

    /// Тот же флаг для расчёта, который о работах ничего не знает и смотрит на атомик.
    pub fn as_atomic(&self) -> &AtomicBool {
        &self.0.stop
    }
}

/// Признак жизни: исполнитель не завис, а занят. Подают его на каждом шаге, хоть тысячу раз в секунду: замка ядра здесь нет. Доля — тоже признак,
/// и подавать его рядом с ней незачем.
///
/// Остановке это не помощник: подаёт его и работа, которой велено остановиться.
#[derive(Clone, Debug)]
pub struct Pulse(Arc<Signal>);

impl Pulse {
    pub fn beat(&self) {
        self.0.beats.fetch_add(1, Ordering::Relaxed);
    }
}

/// Право выполнять работу и обязанность сказать, чем она кончилась: [`Hub::finish_job`](crate::Hub::finish_job).
/// Второго такого же не бывает. Потерянный исполнителем [`JobRun`] — неудача, а не вечное «считается».
#[derive(Debug)]
#[must_use = "работа, брошенная без finish_job, считается сорванной"]
pub struct JobRun {
    pub(super) id: JobId,
    pub(super) kind: String,
    pub(super) input: Option<JobInput>,
    pub(super) versions: InputVersions,
    pub(super) project: Option<ProjectTurn>,
    pub(super) limits: JobLimits,
    pub(super) errand: Option<Errand>,
    pub(super) signal: Arc<Signal>,
    /// Кто смотрит за исполнителями.
    pub(super) for_overseers: Bell,
    pub(super) for_tick: Bell,
    pub(super) is_settled: bool,
}

impl JobRun {
    pub fn id(&self) -> JobId {
        self.id
    }

    pub fn kind(&self) -> &str {
        &self.kind
    }

    pub fn input(&self) -> Option<JobInput> {
        self.input
    }

    /// Для какого проекта. `None` — работе до него дела нет.
    pub fn project(&self) -> Option<ProjectTurn> {
        self.project
    }

    /// Для каких версий входов считать.
    pub fn versions(&self) -> &InputVersions {
        &self.versions
    }

    /// Те ли это входы, для которых работу заказали: ни один не стал другим, не пропал и не прибавился. Проект среди них сверяет сама
    /// сессия, и называть его здесь незачем.
    pub fn is_still_about(&self, current: &InputVersions) -> bool {
        is_same_but_spared(&self.versions, current)
    }

    pub fn limits(&self) -> JobLimits {
        self.limits
    }

    /// Забирает поручение. Второй раз его уже нет.
    pub fn take_errand(&mut self) -> Option<Errand> {
        self.errand.take()
    }

    pub fn stop_flag(&self) -> StopFlag {
        StopFlag(Arc::clone(&self.signal))
    }

    pub fn should_stop(&self) -> bool {
        self.stop_flag().is_raised()
    }

    pub fn pulse(&self) -> Pulse {
        Pulse(Arc::clone(&self.signal))
    }

    /// Слышит только об этой работе: ей велено остановиться, или её разбудили через [`waker`](Self::waker).
    pub fn ear(&self) -> Ear {
        self.signal.bell.ear()
    }

    /// Будит того, кто спит посреди этой работы: чужой поток принёс то, чего она ждала.
    pub fn waker(&self) -> Waker {
        self.signal.bell.waker()
    }

    /// Исполнитель сам велит расчёту остановиться: вход успел устареть, и досчитывать незачем. Чем работа кончилась, он всё равно
    /// обязан сказать.
    pub fn give_up(&self) {
        self.signal.stop();
        // Зависнуть можно и после этого.
        self.for_overseers.ring();
    }
}

impl Drop for JobRun {
    fn drop(&mut self) {
        if !self.is_settled {
            self.signal.lost.store(true, Ordering::Release);
            // Закроет её сессия: сама работа об этом уже не скажет.
            self.for_tick.ring();
        }
    }
}
