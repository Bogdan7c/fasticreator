//! Пишущий поток: файлы, их смена, квота и срок хранения. Место освобождается до записи блока, поэтому
//! журнал не перерастает квоту ни на миг.
use super::{Desk, DiskState, Parcel, Run};
use crate::{
    block::{BlockKind, SIGNATURE, sealed},
    chapter::ChapterWriter,
    entry::{Loss, LossReason, LostRecords, Period},
    settings::{Disk, Levels, Survival},
    storage::{Sink, Storage, is_flat},
};
use std::{
    collections::BTreeSet,
    io,
    path::PathBuf,
    sync::{PoisonError, atomic::Ordering},
    time::{Duration, Instant, SystemTime},
};
use trace::Level;

const EXTENSION: &str = ".fcjournal";

/// Свой ли это файл: чужое в папке журнала не читается, не считается и не удаляется.
pub(crate) fn is_journal_file(name: &str) -> bool {
    is_flat(name)
        && name
            .strip_suffix(EXTENSION)
            .is_some_and(|name| !name.is_empty())
}

/// Файл, который уже лежит в папке.
struct Kept {
    name: String,
    bytes: u64,
    modified: Option<SystemTime>,
    /// `None` — файл прошлого запуска: его часы с нынешними не связаны.
    period: Option<Period>,
}

struct Current {
    name: String,
    sink: Box<dyn Sink>,
    bytes: u64,
    period: Option<Period>,
    opened: Instant,
}

/// Почему глава не записана.
enum Trouble {
    /// Освободить место под неё нечем.
    QuotaHeld,
    Storage(io::Error),
}

impl From<io::Error> for Trouble {
    fn from(error: io::Error) -> Self {
        Self::Storage(error)
    }
}

pub(super) struct Writer {
    folder: PathBuf,
    settings: Disk,
    run: Run,
    storage: Option<Box<dyn Storage>>,
    kept: Vec<Kept>,
    current: Option<Current>,
    /// После отказа хранилища новых попыток до этого мига нет.
    rests_until: Option<Instant>,
    /// Потери, о которых ещё не сказано в файле.
    untold: Vec<Loss>,
    removed_files: u64,
    /// Файлы, которые не удалось удалить.
    stuck: BTreeSet<String>,
    busy: Duration,
    started: Instant,
}

/// Чем кончилась одна глава.
struct Delivered {
    queued_bytes: usize,
    records: u64,
    /// `None` — глава пропущена.
    written_bytes: Option<u64>,
}

/// Что поток нашёл в очереди.
enum Errand {
    Write(Parcel),
    Clear,
    /// Ничего нового, но пришло время проверить сроки.
    Rest,
    Close,
}

impl Writer {
    pub fn new(folder: PathBuf, settings: Disk, run: Run) -> Self {
        Self {
            folder,
            settings,
            run,
            storage: None,
            kept: Vec::new(),
            current: None,
            rests_until: None,
            untold: Vec::new(),
            removed_files: 0,
            stuck: BTreeSet::new(),
            busy: Duration::ZERO,
            started: Instant::now(),
        }
    }

    pub fn work(mut self, desk: &Desk) {
        loop {
            let errand = self.next(desk);
            let began = Instant::now();
            let is_last = matches!(errand, Errand::Close);
            match errand {
                Errand::Write(parcel) => self.deliver(parcel, desk),
                Errand::Clear => {
                    let removed = self.clear();
                    self.report(desk, removed.err().map(Trouble::Storage));
                }
                Errand::Rest => {
                    if self.has_outlived_its_length() {
                        let closed = self.close_current();
                        self.report(desk, closed.err().map(Trouble::Storage));
                    }
                }
                Errand::Close => {
                    let told = self.tell_losses(desk);
                    let closed = self.close_current();
                    let closed = told.and_then(|()| closed.map_err(Trouble::Storage));
                    self.report(desk, closed.err());
                }
            }
            self.busy += began.elapsed();
            if is_last {
                return;
            }
        }
    }

    fn next(&self, desk: &Desk) -> Errand {
        let mut line = desk.line();
        loop {
            if line.is_clearing {
                line.is_clearing = false;
                return Errand::Clear;
            }
            if let Some(parcel) = line.parcels.pop_front() {
                return Errand::Write(parcel);
            }
            if line.is_closing {
                return Errand::Close;
            }
            // Просыпаться есть зачем, только пока открыт файл: у него есть срок.
            line = if let Some(current) = &self.current {
                let length = self.settings.segment_length;
                let left = length.saturating_sub(current.opened.elapsed());
                let waited = desk.changed.wait_timeout(line, left);
                let (line, timeout) = waited.unwrap_or_else(PoisonError::into_inner);
                if timeout.timed_out() {
                    return Errand::Rest;
                }
                line
            } else {
                let waited = desk.changed.wait(line);
                waited.unwrap_or_else(PoisonError::into_inner)
            };
        }
    }

    /// Пропущенное из-за полной очереди, о чём ещё не сказано в файле.
    fn take_skipped(&mut self, desk: &Desk) {
        if let Some((records, period)) = desk.line().skipped.take() {
            self.untold
                .push(lost(LossReason::QueueFull, records, period));
        }
    }

    /// Последнее слово перед закрытием: чего в файле нет.
    fn tell_losses(&mut self, desk: &Desk) -> Result<(), Trouble> {
        self.take_skipped(desk);
        let is_resting = self.is_resting();
        if self.untold.is_empty() || is_resting {
            return Ok(());
        }
        self.write(None).map(drop)
    }

    fn is_resting(&self) -> bool {
        let until = self.rests_until;
        until.is_some_and(|until| Instant::now() < until)
    }

    fn deliver(&mut self, parcel: Parcel, desk: &Desk) {
        self.take_skipped(desk);
        let bytes = parcel.content.len();
        let (written, trouble) = if self.is_resting() {
            (Err(LossReason::StorageFailed), None)
        } else {
            match self.write(Some(&parcel)) {
                Ok(written) => (Ok(written), None),
                Err(trouble) => {
                    let reason = match &trouble {
                        Trouble::QuotaHeld => LossReason::QuotaReached,
                        Trouble::Storage(_) => LossReason::StorageFailed,
                    };
                    (Err(reason), Some(trouble))
                }
            }
        };
        if let Err(reason) = written {
            self.untold
                .push(lost(reason, parcel.records, parcel.period));
            self.merge_untold();
        }
        let delivered = Delivered {
            queued_bytes: bytes,
            records: parcel.records,
            written_bytes: written.ok(),
        };
        self.tell(desk, trouble, Some(delivered));
        desk.changed.notify_all();
    }

    /// Записывает потери, о которых ещё не сказано, и главу, если она есть. Говорит, сколько байт прибавилось.
    fn write(&mut self, parcel: Option<&Parcel>) -> Result<u64, Trouble> {
        let compression = self.settings.compression;
        let losses = self.losses_block()?;
        let chapter = parcel.map(|parcel| sealed(BlockKind::Chapter, &parcel.content, compression));
        let blocks: Vec<Vec<u8>> = losses.into_iter().chain(chapter.transpose()?).collect();
        let bytes: u64 = blocks.iter().map(|block| block.len() as u64).sum();
        self.open_storage()?;
        self.close_if_full(bytes)?;
        let opening = match &self.current {
            Some(_) => None,
            None => Some(self.opening()?),
        };
        let opening_bytes = opening.as_ref().map_or(0, |bytes| bytes.len() as u64);
        self.free_room(bytes + opening_bytes)?;
        let result = self.append(
            opening.as_deref(),
            &blocks,
            parcel.map(|parcel| parcel.period),
        );
        if let Err(error) = result {
            // Файл мог оборваться посреди блока: дописывать в него нельзя, начнём новый.
            self.abandon_current();
            return Err(error.into());
        }
        self.untold.clear();
        Ok(bytes + opening_bytes)
    }

    fn append(
        &mut self,
        opening: Option<&[u8]>,
        blocks: &[Vec<u8>],
        period: Option<Period>,
    ) -> io::Result<()> {
        if let Some(opening) = opening {
            let number = self.run.next_file.fetch_add(1, Ordering::Relaxed);
            let name = format!("{}-{number:06}{EXTENSION}", self.run.name);
            let storage = self.storage.as_mut().ok_or_else(not_opened)?;
            let sink = storage.create(&name)?;
            let current = self.current.insert(Current {
                name,
                sink,
                bytes: 0,
                period: None,
                opened: Instant::now(),
            });
            current.put(opening)?;
        }
        let current = self.current.as_mut().ok_or_else(not_opened)?;
        for block in blocks {
            current.put(block)?;
        }
        current.sink.flush()?;
        if self.settings.survives == Survival::PowerLoss {
            current.sink.settle()?;
        }
        current.period = match (current.period, period) {
            (Some(known), Some(period)) => Some(known.joined(period)),
            (known, period) => known.or(period),
        };
        Ok(())
    }

    /// Подпись и первый блок нового файла.
    fn opening(&self) -> io::Result<Vec<u8>> {
        let content = self.run.opening.encoded();
        let mut bytes = SIGNATURE.to_vec();
        bytes.extend(sealed(BlockKind::Opening, &content, 0)?);
        Ok(bytes)
    }

    /// Рассказ о пропущенном отдельной главой: в готовую его уже не вписать.
    fn losses_block(&self) -> io::Result<Option<Vec<u8>>> {
        let periods = self.untold.iter().map(|loss| loss.during);
        let Some(period) = periods.reduce(Period::joined) else {
            return Ok(None);
        };
        let mut chapter = ChapterWriter::default();
        self.untold
            .iter()
            .cloned()
            .for_each(|loss| chapter.lose(loss));
        // О подробности записи эта глава не говорит ничего и рассказу её не убавляет.
        let content = chapter.finish(period, &Levels::everywhere(Level::Trace), &[]);
        sealed(BlockKind::Chapter, &content, self.settings.compression).map(Some)
    }

    /// Пока диск не отвечает, список потерь не растёт: одинаковые складываются.
    fn merge_untold(&mut self) {
        let mut merged: Vec<Loss> = Vec::new();
        for loss in self.untold.drain(..) {
            let same = merged.iter_mut().find(|known| known.reason == loss.reason);
            match (same, loss.records) {
                (Some(known), LostRecords::Exactly(more)) => {
                    known.during = known.during.joined(loss.during);
                    if let LostRecords::Exactly(records) = &mut known.records {
                        *records += more;
                    }
                }
                _ => merged.push(loss),
            }
        }
        self.untold = merged;
    }

    fn open_storage(&mut self) -> io::Result<()> {
        if self.storage.is_none() {
            let mut storage = self.run.storages.folder(&self.folder)?;
            self.kept = kept_files(&mut *storage)?;
            self.storage = Some(storage);
            self.remove_expired();
        }
        Ok(())
    }

    fn close_if_full(&mut self, more: u64) -> io::Result<()> {
        let is_full = self
            .current
            .as_ref()
            .is_some_and(|current| current.bytes + more > self.settings.segment_bytes);
        if is_full || self.has_outlived_its_length() {
            self.close_current()?;
        }
        Ok(())
    }

    fn has_outlived_its_length(&self) -> bool {
        let current = self.current.as_ref();
        current.is_some_and(|current| current.opened.elapsed() >= self.settings.segment_length)
    }

    fn close_current(&mut self) -> io::Result<()> {
        let Some(mut current) = self.current.take() else {
            return Ok(());
        };
        let closing = sealed(BlockKind::Closing, &[], 0)?;
        let has_room =
            self.used() + current.bytes + closing.len() as u64 <= self.settings.quota_bytes;
        let mut closed = Ok(());
        if has_room {
            closed = current.put(&closing).and_then(|()| current.sink.settle());
        }
        self.keep(current);
        self.remove_expired();
        closed
    }

    fn abandon_current(&mut self) {
        if let Some(current) = self.current.take() {
            self.keep(current);
        }
        // Сколько легло на диск на самом деле, знает только хранилище. Не скажет — остаётся свой счёт,
        // он не меньше настоящего.
        if let Some(storage) = &mut self.storage
            && let Ok(mut files) = kept_files(&mut **storage)
        {
            for file in &mut files {
                let known = self.kept.iter().find(|known| known.name == file.name);
                file.period = known.and_then(|known| known.period);
            }
            self.kept = files;
        }
    }

    fn keep(&mut self, current: Current) {
        self.kept.push(Kept {
            name: current.name,
            bytes: current.bytes,
            modified: Some(SystemTime::now()),
            period: current.period,
        });
    }

    fn used(&self) -> u64 {
        self.kept.iter().map(|file| file.bytes).sum()
    }

    /// Освобождает место под столько байт: удаляет самые старые файлы, кроме закреплённых.
    fn free_room(&mut self, more: u64) -> Result<(), Trouble> {
        let current = self.current.as_ref().map_or(0, |current| current.bytes);
        let mut index = 0;
        while self.used() + current + more > self.settings.quota_bytes {
            let file = self.kept.get(index).ok_or(Trouble::QuotaHeld)?;
            // Не удалился — следующий по старшинству может оказаться сговорчивее.
            if self.is_held(file) || !self.remove(index) {
                index += 1;
            }
        }
        Ok(())
    }

    fn is_held(&self, file: &Kept) -> bool {
        file.period
            .is_some_and(|period| self.run.holds.covers(period))
    }

    /// `false` — файл держит кто-то другой, и он остаётся в счёте: место он занимает.
    fn remove(&mut self, index: usize) -> bool {
        let Some(storage) = &mut self.storage else {
            return false;
        };
        let name = &self.kept[index].name;
        if storage.remove(name).is_err() {
            self.stuck.insert(name.clone());
            return false;
        }
        self.stuck.remove(name);
        self.kept.remove(index);
        self.removed_files += 1;
        true
    }

    fn remove_expired(&mut self) {
        let Some(keep_for) = self.settings.keep_for else {
            return;
        };
        let now = SystemTime::now();
        self.remove_where(|file| {
            let age = file.modified.and_then(|at| now.duration_since(at).ok());
            age.is_some_and(|age| age > keep_for)
        });
    }

    fn clear(&mut self) -> io::Result<()> {
        self.open_storage()?;
        self.remove_where(|_| true);
        Ok(())
    }

    /// Удаляет незакреплённые файлы.
    fn remove_where(&mut self, is_unwanted: impl Fn(&Kept) -> bool) {
        let mut index = 0;
        while let Some(file) = self.kept.get(index) {
            let is_removed = is_unwanted(file) && !self.is_held(file) && self.remove(index);
            if !is_removed {
                index += 1;
            }
        }
    }

    fn report(&mut self, desk: &Desk, trouble: Option<Trouble>) {
        self.tell(desk, trouble, None);
    }

    /// Обновляет состояние за один раз: кто дождался пустой очереди, тот видит и всё остальное.
    fn tell(&mut self, desk: &Desk, trouble: Option<Trouble>, delivered: Option<Delivered>) {
        let current = self.current.as_ref().map_or(0, |current| current.bytes);
        let used_bytes = self.used() + current;
        let free_bytes = self
            .storage
            .as_mut()
            .and_then(|storage| storage.free_bytes());
        let mut line = desk.line();
        let line = &mut *line;
        let is_caught_up = line.skipped.is_none();
        let status = &mut line.status;
        if let Some(delivered) = delivered {
            line.bytes -= delivered.queued_bytes;
            match delivered.written_bytes {
                Some(bytes) => {
                    status.written_bytes += bytes;
                    status.written_records += delivered.records;
                    if is_caught_up {
                        status.state = DiskState::Writing;
                    }
                }
                None => status.skipped_records += delivered.records,
            }
        }
        status.used_bytes = used_bytes;
        status.free_bytes = free_bytes;
        status.removed_files = self.removed_files;
        status.stuck_files = self.stuck.len() as u64;
        let lived = self.started.elapsed().as_micros().max(1);
        let permille = self.busy.as_micros() * 1000 / lived;
        status.busy_permille = u32::try_from(permille).unwrap_or(u32::MAX);
        match trouble {
            None => {}
            Some(Trouble::QuotaHeld) => status.state = DiskState::QuotaHeld,
            Some(Trouble::Storage(error)) => {
                status.state = match error.kind() {
                    io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                        DiskState::StorageFull
                    }
                    _ => DiskState::Failed,
                };
                // Только вид: текст ошибки называет полный путь.
                status.last_failure = Some(error.kind().to_string());
                self.rests_until = Some(Instant::now() + self.settings.retry_after);
            }
        }
    }
}

impl Current {
    fn put(&mut self, bytes: &[u8]) -> io::Result<()> {
        // Счёт растёт до записи: при отказе часть байт могла лечь на диск.
        self.bytes += bytes.len() as u64;
        self.sink.write_all(bytes)
    }
}

fn lost(reason: LossReason, records: u64, period: Period) -> Loss {
    Loss::of_many(reason, LostRecords::Exactly(records), period)
}

fn not_opened() -> io::Error {
    io::Error::other("файл журнала не открыт")
}

/// Файлы журнала, старые раньше новых: время запуска стоит в начале имени.
fn kept_files(storage: &mut dyn Storage) -> io::Result<Vec<Kept>> {
    let files = storage.files()?.into_iter();
    let mut files: Vec<Kept> = files
        .filter(|file| is_journal_file(&file.name))
        .map(|file| Kept {
            name: file.name,
            bytes: file.bytes,
            modified: file.modified,
            period: None,
        })
        .collect();
    files.sort_by(|one, other| one.name.cmp(&other.name));
    Ok(files)
}
