//! Один проход рекордера: забрать новое из колец, узнать беду, закрепить фрагмент, отдать главу диску.
//!
//! Проход никогда не ждёт диска и ничего не пишет в журнал сам: о своём состоянии рекордер рассказывает
//! только через [`Status`].
use crate::{
    captures::CaptureStore,
    chapter::ChapterWriter,
    disk::{DiskSink, DiskState, DiskStatus, Parcel, Run, Sent, Watching},
    entry::{Clock, Kinds, Loss, LostRecords, Period, is_wanted},
    flight::locked,
    fragments::{FragmentId, Outcome, PinRefused, Shelf},
    history::LevelHistory,
    settings::{Levels, Settings, milliseconds_of},
    status::{Cost, MemoryStatus, Metric, Status, Unavailable, WhyUnavailable},
    trigger::{Fired, Pinned, Requests, Signal, TriggerKind, Watch, WhoCaptures, is_own},
};
use std::{
    any::Any,
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use trace::{ClockId, Level, Moment, Reader, Recorder, Start, Subsystem, ThreadNumber, Window};

/// Сколько потоку спать до следующего прохода.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rest {
    For(Duration),
    /// Делать нечего, пока не позовут.
    UntilWoken,
}

pub(crate) struct Collector {
    recorder: Recorder,
    run: Run,
    settings: Arc<Settings>,
    /// `None` — записи сейчас никому не нужны сразу: ни диску, ни триггерам.
    reader: Option<Reader>,
    read_until: Moment,
    watch: Watch,
    kinds: Kinds,
    pub shelf: Shelf,
    outbox: Outbox,
    disk: Option<DiskSink>,
    /// Прежний приёмник и его папка: он может ещё дописывать.
    previous_disk: Option<(PathBuf, Watching)>,
    /// Почему диска нет, если его нет.
    without_disk: DiskStatus,
    disk_since: Moment,
    displaced_from_disk: u64,
    /// Сколько спать между проходами сейчас.
    rest: Duration,
    /// Общая с теми, кто строит рассказы: им она нужна уже без замка на рекордере.
    history: Arc<Mutex<LevelHistory>>,
    meter: Meter,
    /// Кому сказать о закреплённом фрагменте.
    listener: Option<PinListener>,
    /// Что слушатель отдал отпустить: заберут отсюда и отпустят уже без замка.
    left: Vec<Left>,
}

/// Чужое, которое осталось отпустить. Что с ним случится при этом, рекордер не знает: могут и позвать его самого.
pub(crate) type Left = Box<dyn Any + Send>;

/// Закреплённый фрагмент и вопрос «жив ли ещё такой»: по нему слушатель забывает своё о прежних. Взятое по дороге он отдаёт.
pub(crate) type PinListener = Box<dyn Fn(Pinned, &dyn Fn(FragmentId) -> bool) -> Left + Send>;

/// Глава, которую ещё собирают для диска.
struct Outbox {
    chapter: ChapterWriter,
    /// Глава рассказывает обо всём времени с этого момента.
    since: Moment,
    /// Самая старая запись в главе: чужой поток мог положить её чуть раньше.
    oldest: Moment,
    /// Когда появилось первое, ради чего главу стоит писать.
    waiting_since: Option<Moment>,
    /// Последняя отправленная сверка каждых часов.
    clocks: HashMap<ClockId, i64>,
    /// Приёмник уже получил от нас хоть одну главу.
    has_sent: bool,
}

impl Collector {
    pub fn new(
        recorder: Recorder,
        run: Run,
        signals: Vec<Signal>,
        settings: Arc<Settings>,
        history: Arc<Mutex<LevelHistory>>,
    ) -> Self {
        let now = recorder.now();
        Self {
            reader: None,
            read_until: now,
            watch: Watch::new(signals),
            kinds: Kinds::default(),
            shelf: Shelf::new(run.holds.clone()),
            outbox: Outbox::starting_at(now),
            disk: None,
            previous_disk: None,
            without_disk: DiskStatus::resting(DiskState::Off, &settings.disk),
            disk_since: now,
            displaced_from_disk: 0,
            rest: settings.pace.collect_every,
            history,
            meter: Meter::new(),
            settings,
            run,
            recorder,
            listener: None,
            left: Vec::new(),
        }
    }

    /// Прежнего слушателя отдаёт: у него тоже своё, и отпускают его без замка.
    #[must_use = "отпустить прежнего надо уже без замка"]
    pub fn tell_pinned(&mut self, listener: PinListener) -> Option<PinListener> {
        self.listener.replace(listener)
    }

    /// Всё, что пора отпустить, — тому, кто сделает это без замка.
    #[must_use = "отпустить надо уже без замка"]
    pub fn take_left(&mut self) -> Vec<Left> {
        std::mem::take(&mut self.left)
    }

    fn tell(&mut self, fragment: FragmentId, fired: Fired, captures: WhoCaptures) {
        if let Some(listener) = &self.listener {
            let holds = &self.shelf.holds;
            let pinned = Pinned {
                fragment,
                fired,
                captures,
            };
            let left = listener(pinned, &|id| holds.has(id));
            self.left.push(left);
        }
    }

    /// Включает то, что просят настройки. К возврату читатель уже стоит на месте: события, случившиеся
    /// сразу после запуска, не проскочат мимо него.
    pub fn begin(&mut self) {
        if self.settings.disk.enabled {
            self.open_disk();
        }
        self.set_ring_levels();
        self.place_reader();
        self.outbox = Outbox::starting_at(self.read_until);
    }

    pub fn apply(&mut self, settings: Arc<Settings>) {
        // Прежние настройки диска его не перезапускают: закончившая своё время запись не начнётся снова
        // от правки чужой ручки.
        let is_same_disk = self.settings.disk == settings.disk;
        if !is_same_disk {
            // Прежняя запись кончается, а новая начинается одним и тем же мигом. К нему в кольца уже пишут
            // всё, что нужно обеим, поэтому ни щели, ни лишнего обещания между ними нет.
            let both = self.settings.ring_levels().joined(&settings.ring_levels());
            self.write_to_rings(both);
            self.read();
            // Собранное по прежним настройкам дописывает прежний приёмник, и его никто не ждёт.
            self.close_disk(DiskState::Off);
        }
        self.settings = settings;
        if !is_same_disk && self.settings.disk.enabled {
            self.open_disk();
        }
        self.set_ring_levels();
        self.place_reader();
        if !is_same_disk {
            self.outbox = Outbox::starting_at(self.read_until);
        }
    }

    /// Ставит читателя, если записи нужны диску или триггерам, и убирает, если никому. Ответ — ищут ли в
    /// записях беду.
    fn place_reader(&mut self) -> bool {
        // Без приёмников закреплять некуда, и искать беду незачем.
        let is_recording = self.disk.is_some() || self.settings.memory.enabled;
        let is_watching = is_recording && !self.watch.is_idle(&self.settings.triggers);
        if self.disk.is_none() && !is_watching {
            self.reader = None;
        } else if self.reader.is_none() {
            self.reader = Some(self.recorder.reader(Start::Now));
            self.read_until = self.recorder.now();
        }
        is_watching
    }

    fn open_disk(&mut self) {
        let Some(folder) = self.settings.disk.folder.clone() else {
            self.without_disk = DiskStatus::resting(DiskState::NoFolder, &self.settings.disk);
            return;
        };
        let previous = self.previous_disk.as_ref();
        let predecessor = previous
            .filter(|(place, _)| *place == folder)
            .map(|(_, watching)| watching.clone());
        match DiskSink::start(folder, &self.settings, self.run.clone(), predecessor) {
            Ok(sink) => {
                self.disk_since = self.recorder.now();
                self.displaced_from_disk = 0;
                self.disk = Some(sink);
            }
            Err(error) => {
                self.without_disk = DiskStatus {
                    last_failure: Some(error.kind().to_string()),
                    ..DiskStatus::resting(DiskState::Failed, &self.settings.disk)
                };
            }
        }
    }

    fn close_disk(&mut self, state: DiskState) {
        if let Some(disk) = self.disk.take() {
            // Последняя глава нужна и пустая: без неё тишина перед выключением сошла бы за пропуск.
            if self.outbox.has_sent || !self.outbox.chapter.is_empty() {
                self.outbox
                    .send(&disk, &self.settings, &self.recorder, self.read_until);
            }
            disk.ask_to_close();
            let folder = self.settings.disk.folder.clone();
            self.previous_disk = folder.map(|folder| (folder, disk.watching()));
            self.without_disk = DiskStatus {
                state,
                queued_bytes: 0,
                ..disk.status()
            };
        } else {
            self.without_disk = DiskStatus::resting(state, &self.settings.disk);
        }
    }

    fn set_ring_levels(&mut self) {
        let levels = match self.disk {
            Some(_) => self.settings.ring_levels(),
            None if self.settings.memory.enabled => self.settings.memory.levels.clone(),
            None => Levels::everywhere(Level::Off),
        };
        self.write_to_rings(levels);
    }

    fn write_to_rings(&mut self, levels: Levels) {
        for subsystem in Subsystem::ALL {
            self.recorder.set_level(*subsystem, levels.of(*subsystem));
        }
        // Время берётся после смены: миг, когда писали ещё по-старому, подробным не назовётся.
        let now = self.recorder.now();
        locked(&self.history).change(now, levels);
    }

    pub fn turn(&mut self, requests: &Requests) -> Rest {
        let began = Instant::now();
        for fired in requests.take() {
            self.fire(fired, 0);
        }
        let patience = self.settings.pace.wait_for_writers;
        self.shelf.collect(self.recorder.now(), patience);
        self.read();
        self.flush_if_due();
        self.stop_disk_if_due();
        self.meter.add(began.elapsed(), &self.recorder);
        if self.reader.is_some() || self.shelf.is_collecting() {
            Rest::For(self.rest)
        } else {
            Rest::UntilWoken
        }
    }

    fn read(&mut self) {
        let is_watching = self.place_reader();
        let Self {
            settings,
            watch,
            kinds,
            outbox,
            disk,
            reader: Some(reader),
            recorder,
            ..
        } = self
        else {
            return;
        };
        let mut fired = BTreeMap::<TriggerKind, (Fired, u64)>::new();
        let mut fullest = Fullest::default();
        let losses = reader.read_each(|record| {
            fullest.count(record.thread);
            let is_own = is_own(&record);
            if is_watching
                && !is_own
                && let Some(new) = watch.judge(&record, &settings.triggers)
            {
                // Кольца читаются по очереди, поэтому первая по времени приходит не первой.
                let first = fired.entry(new.kind);
                first
                    .and_modify(|(first, repeats)| {
                        first.at = first.at.min(new.at);
                        *repeats += 1;
                    })
                    .or_insert((new, 0));
            }
            if let Some(disk) = disk
                && is_wanted(&settings.disk.levels, &record)
            {
                outbox.chapter.add(&kinds.entry(&record));
                outbox.oldest = outbox.oldest.min(record.written);
                if !is_own {
                    outbox.waiting_since.get_or_insert(record.written);
                }
                if outbox.chapter.bytes() as u64 >= settings.disk.block_bytes {
                    outbox.send(disk, settings, recorder, recorder.now());
                }
            }
        });
        let now = reader.read_until();
        if disk.is_some() {
            let during = Period {
                from: self.read_until,
                to: now,
            };
            let is_everything_wanted = settings.disk.levels.covers(&settings.ring_levels());
            for loss in &losses {
                let loss = Loss::of(loss, during);
                self.displaced_from_disk += match loss.records {
                    LostRecords::Exactly(records) | LostRecords::AtMost(records) => records,
                    LostRecords::Unknown => 0,
                };
                outbox.chapter.lose(if is_everything_wanted {
                    loss
                } else {
                    loss.weakened()
                });
                outbox.waiting_since.get_or_insert(now);
            }
        }
        self.read_until = now;
        let is_late = losses
            .iter()
            .any(|loss| loss.reason == trace::LossReason::Displaced);
        let ring = settings.memory.records_per_thread.into();
        self.rest = fullest.next_rest(self.rest, is_late, ring, settings.pace.collect_every);
        for (fired, repeats) in fired.into_values() {
            self.fire(fired, repeats);
        }
    }

    /// `repeats` — сколько ещё таких же сработало в том же проходе.
    fn fire(&mut self, fired: Fired, repeats: u64) {
        let outcome = self
            .shelf
            .fire(fired, repeats, &self.recorder, &self.settings);
        if let Outcome::Pinned(fragment) = outcome {
            self.tell(fragment, fired, WhoCaptures::TheListener);
            self.pins_changed();
        }
        if outcome != Outcome::Refused(PinRefused::RecordingIsOff) && self.disk.is_some() {
            self.outbox.chapter.fire(fired);
            self.outbox.waiting_since.get_or_insert(fired.at);
        }
    }

    pub fn pin(&mut self, window: Window, captures: WhoCaptures) -> Result<FragmentId, PinRefused> {
        let fired = Fired {
            kind: TriggerKind::Manual,
            at: self.recorder.now(),
        };
        let pinned = self
            .shelf
            .pin(fired, window, &self.recorder, &self.settings);
        if let Ok(fragment) = pinned {
            self.tell(fragment, fired, captures);
            self.pins_changed();
        }
        if pinned.is_ok() && self.disk.is_some() {
            self.outbox.chapter.fire(fired);
            self.outbox.waiting_since.get_or_insert(fired.at);
        }
        pinned
    }

    pub fn keep(&mut self, id: FragmentId) -> bool {
        let is_kept = self.shelf.keep(id);
        self.pins_changed();
        is_kept
    }

    /// Диск выключен — закрепление в папке остаётся: снимет его следующий приёмник этого запуска, а в следующем запуске оно
    /// окажется среди сбережённых раньше.
    pub fn release(&mut self, id: FragmentId) -> bool {
        let is_released = self.shelf.release(id);
        self.pins_changed();
        is_released
    }

    /// Закреплённое лежит и рядом с журналом: приёмник на диске приводит его там к нынешнему.
    fn pins_changed(&self) {
        if let Some(disk) = &self.disk {
            disk.pins_changed();
        }
    }

    fn flush_if_due(&mut self) {
        let flush_every = self.settings.disk.flush_every;
        let now = self.recorder.now();
        let waiting = self.outbox.waiting_since;
        if waiting.is_some_and(|since| now >= since + flush_every) {
            self.send_chapter();
        }
    }

    fn send_chapter(&mut self) {
        if let Some(disk) = &self.disk
            && !self.outbox.chapter.is_empty()
        {
            self.outbox
                .send(disk, &self.settings, &self.recorder, self.read_until);
        }
    }

    fn stop_disk_if_due(&mut self) {
        let is_over = self
            .settings
            .disk
            .stop_after
            .is_some_and(|length| self.recorder.now() >= self.disk_since + length);
        if is_over && self.disk.is_some() {
            self.close_disk(DiskState::Finished);
            self.set_ring_levels();
        }
    }

    /// Отдаёт диску всё собранное, не дожидаясь срока.
    pub fn flush(&mut self, requests: &Requests) {
        self.turn(requests);
        self.send_chapter();
    }

    pub fn disk(&self) -> Option<&DiskSink> {
        self.disk.as_ref()
    }

    /// Все, кто ещё может писать: прежний приёмник и нынешний.
    pub fn writing(&self) -> Vec<Watching> {
        let previous = self.previous_disk.iter();
        let previous = previous.map(|(_, watching)| watching.clone());
        previous
            .chain(self.disk.iter().map(DiskSink::watching))
            .collect()
    }

    /// Последний проход: диск просят дописать и закрыться.
    pub fn close(&mut self, requests: &Requests) -> Vec<Watching> {
        self.flush(requests);
        if let Some(disk) = &self.disk {
            disk.ask_to_close();
        }
        self.writing()
    }

    pub fn status(&self, requests: &Requests, captures: &CaptureStore) -> Status {
        let settings = &*self.settings;
        let rings = self.recorder.status();
        let now = self.recorder.now();
        let disk = self
            .disk
            .as_ref()
            .map_or_else(|| self.without_disk.clone(), DiskSink::status);
        let disk = DiskStatus {
            displaced_records: self.displaced_from_disk,
            ..disk
        };
        let remembers = self.recorder.whole_since();
        let mut unavailable = vec![Unavailable {
            metric: Metric::CostOnWriters,
            why: WhyUnavailable::MeasuringCostsMore,
        }];
        let mut lack = |is_lacking: bool, metric, why| {
            if is_lacking {
                unavailable.push(Unavailable { metric, why });
            }
        };
        let is_disk_silent = disk.used_bytes == 0;
        lack(
            is_disk_silent,
            Metric::DiskUse,
            WhyUnavailable::NothingWritten,
        );
        lack(
            is_disk_silent && disk.free_bytes.is_none(),
            Metric::FreeSpace,
            WhyUnavailable::NothingWritten,
        );
        lack(
            !is_disk_silent && disk.free_bytes.is_none(),
            Metric::FreeSpace,
            WhyUnavailable::StorageDoesNotSay,
        );
        let clocks = self.recorder.clock_book();
        let has_silent_clock = clocks
            .histories()
            .any(|(_, clock)| clock.samples.is_empty());
        lack(
            has_silent_clock,
            Metric::DeviceTime,
            WhyUnavailable::ClocksNotCompared,
        );
        lack(
            self.meter.last.is_none(),
            Metric::Rates,
            WhyUnavailable::NotMeasuredYet,
        );
        Status {
            memory: MemoryStatus {
                is_on: settings.memory.enabled,
                rings_bytes: rings.memory_used as u64,
                rings_limit: rings.memory_limit as u64,
                remembers_ms: remembers
                    .map(|since| milliseconds_of(now.since(since).unwrap_or_default())),
                records: rings.written,
                displaced: rings.displaced,
                unplaced: rings.unplaced,
                threads: rings.threads_writing,
                threads_limit: rings.threads_limit,
                pinned_bytes: self.shelf.bytes(),
                pinned_limit: settings.memory.pinned_bytes,
                captured_bytes: captures.bytes(),
                captured_limit: settings.captures.memory_bytes,
            },
            fragments: self.shelf.infos(now),
            refused_fragments: self.shelf.refused,
            last_refusal: self.shelf.last_refusal,
            replaced_fragments: self.shelf.replaced,
            merged_requests: requests.merged(),
            cost: Cost {
                disk_permille: disk.busy_permille,
                ..self.meter.last.unwrap_or_default()
            },
            is_deep: settings.is_deep(),
            unavailable,
            disk,
        }
    }
}

impl Outbox {
    fn starting_at(now: Moment) -> Self {
        Self {
            chapter: ChapterWriter::default(),
            since: now,
            oldest: Period::ALWAYS.to,
            waiting_since: None,
            clocks: HashMap::new(),
            has_sent: false,
        }
    }

    /// `until` — до какого мига кольца уже прочитаны: глава ручается за всё это время.
    fn send(&mut self, disk: &DiskSink, settings: &Settings, recorder: &Recorder, until: Moment) {
        let until = until.max(self.since);
        let period = Period {
            from: self.since.min(self.oldest),
            to: until,
        };
        let clocks = self.new_samples(recorder);
        let records = self.chapter.entries();
        let content = self.chapter.finish(period, &settings.disk.levels, &clocks);
        let sent = disk.send(Parcel {
            content,
            records,
            period,
        });
        if sent == Sent::Queued {
            for clock in &clocks {
                if let Some(last) = clock.samples.last() {
                    self.clocks.insert(clock.id, last.device_nanoseconds);
                }
            }
        }
        self.has_sent = true;
        self.since = until;
        self.oldest = Period::ALWAYS.to;
        self.waiting_since = None;
    }

    /// Сверки часов, которых диск ещё не видел, и последняя из виденных: если старые файлы удалят, перевести
    /// время новых записей всё равно будет чем.
    fn new_samples(&self, recorder: &Recorder) -> Vec<Clock> {
        let book = recorder.clock_book();
        let clocks = book.histories().map(|(id, history)| {
            let id = ClockId::Device(id);
            let sent = self.clocks.get(&id).copied().unwrap_or(i64::MIN);
            let samples = history.samples.iter();
            Clock {
                id,
                name: history.name.name().to_owned(),
                drift_parts_per_million: history.drift_parts_per_million,
                samples: samples
                    .filter(|sample| sample.device_nanoseconds >= sent)
                    .copied()
                    .collect(),
            }
        });
        clocks.collect()
    }
}

/// Сколько записей за проход дало самое полное кольцо. Записи приходят кольцо за кольцом.
#[derive(Default)]
struct Fullest {
    thread: Option<ThreadNumber>,
    run: u64,
    most: u64,
}

/// Чаще заглядывать нет смысла: дешевле увеличить кольцо, и потери об этом скажут.
const SHORTEST_REST: Duration = Duration::from_millis(1);

impl Fullest {
    fn count(&mut self, thread: ThreadNumber) {
        if self.thread != Some(thread) {
            self.thread = Some(thread);
            self.run = 0;
        }
        self.run += 1;
        self.most = self.most.max(self.run);
    }

    /// Кольцо заполняется больше чем наполовину — спать вдвое меньше; пусто хотя бы на семь восьмых — вдвое
    /// дольше, но не дольше назначенного настройками.
    fn next_rest(&self, rest: Duration, is_late: bool, ring: u64, longest: Duration) -> Duration {
        let next = if is_late || self.most > ring / 2 {
            rest / 2
        } else if self.most < ring / 8 {
            rest * 2
        } else {
            rest
        };
        next.max(SHORTEST_REST).min(longest)
    }
}

/// Скорость и загрузка за последнее целое окно.
struct Meter {
    window: Instant,
    busy: Duration,
    written: u64,
    last: Option<Cost>,
}

/// Короче — число дрожит, длиннее — индикатор запаздывает. На запись не влияет.
const METER_WINDOW: Duration = Duration::from_secs(1);

impl Meter {
    fn new() -> Self {
        Self {
            window: Instant::now(),
            busy: Duration::ZERO,
            written: 0,
            last: None,
        }
    }

    fn add(&mut self, busy: Duration, recorder: &Recorder) {
        self.busy += busy;
        let passed = self.window.elapsed();
        if passed < METER_WINDOW {
            return;
        }
        let written = recorder.status().written;
        let per_second = |count: u128| count * 1_000_000 / passed.as_micros().max(1);
        let records = per_second(u128::from(written.saturating_sub(self.written)));
        let permille = self.busy.as_micros() * 1000 / passed.as_micros().max(1);
        self.last = Some(Cost {
            records_per_second: u64::try_from(records).unwrap_or(u64::MAX),
            collector_permille: u32::try_from(permille).unwrap_or(u32::MAX),
            disk_permille: 0,
        });
        *self = Self {
            window: Instant::now(),
            busy: Duration::ZERO,
            written,
            last: self.last,
        };
    }
}

#[cfg(test)]
#[path = "collector_tests.rs"]
mod tests;
