//! Пишущий поток: файлы, их смена, квота и срок хранения. Место освобождается до записи блока, поэтому
//! журнал не перерастает квоту ни на миг. Отметки о сбережённом ([`pins`]) в квоту не входят.
mod holding;

use super::{
    Desk, DiskState, Marks, Parcel, Run,
    files::{Kept, Span, file_name, is_ours, kept_files},
    pins::{self, DiskPin},
    telling::Telling,
};
use crate::{
    block::{BlockKind, SIGNATURE, sealed},
    chapter::ChapterWriter,
    coverage::FileNumber,
    entry::{Loss, LossReason, LostRecords, Period},
    settings::{Disk, Levels, Survival},
    storage::{Claim, Sink, Storage},
};
use holding::Grip;
use std::{
    collections::BTreeSet,
    io,
    path::PathBuf,
    sync::{PoisonError, atomic::Ordering},
    time::{Duration, Instant, SystemTime},
};
use trace::Level;

/// Папка, занятая этим потоком: пока он не кончится, другие в неё не пишут.
struct Claimed {
    storage: Box<dyn Storage>,
    _claim: Box<dyn Send>,
}

struct Current {
    name: String,
    number: u64,
    sink: Box<dyn Sink>,
    bytes: u64,
    /// Дошла ли до файла целиком хоть одна глава.
    has_chapter: bool,
    telling: Telling,
    opened: Instant,
}

/// Почему глава не записана.
enum Trouble {
    /// Освободить место под неё нечем.
    QuotaHeld,
    /// В папку пишет другая программа.
    FolderBusy,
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
    storage: Option<Claimed>,
    kept: Vec<Kept>,
    /// Закрепления, которые лежат в папке: и свои, и прошлых запусков.
    pins: Vec<DiskPin>,
    /// Что из сбережённого человеком отмечено и что нет, и вид отказа, о котором ещё не сказано.
    marks: Marks,
    mark_failure: Option<String>,
    /// Когда вернуться к отметкам, если поставить их не вышло. `None` — возвращаться не к чему.
    pins_retry_at: Option<Instant>,
    current: Option<Current>,
    /// После отказа хранилища новых попыток до этого мига нет.
    rests_until: Option<Instant>,
    /// Что назвать причиной пропусков, пока поток отдыхает.
    rests_because: LossReason,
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
    /// Привести закрепления на диске к нынешним; внутри — сколько их перемен уже учтено.
    Pins(u64),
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
            pins: Vec::new(),
            marks: Marks::default(),
            mark_failure: None,
            pins_retry_at: None,
            current: None,
            rests_until: None,
            rests_because: LossReason::StorageFailed,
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
                    self.report(desk, removed.err());
                }
                Errand::Pins(changes) => {
                    let forgotten = std::mem::take(&mut desk.line().forgotten);
                    self.forget(&forgotten);
                    let settled = self.settle_pins();
                    self.report(desk, settled.err());
                    desk.line().pins_settled = changes;
                    desk.changed.notify_all();
                }
                Errand::Rest => {
                    if self.has_outlived_its_length() {
                        let closed = self.close_current();
                        self.report(desk, closed.err().map(Trouble::Storage));
                    }
                    if self.pins_retry_at.is_some_and(|at| at <= Instant::now()) {
                        let settled = self.settle_pins();
                        self.report(desk, settled.err());
                    }
                }
                Errand::Close => {
                    let told = self.tell_losses(desk);
                    let closed = self.close_current();
                    let closed = told.and_then(|()| closed.map_err(Trouble::Storage));
                    // Последняя возможность: после закрытия к отметкам не вернётся никто.
                    let settled = match self.pins_retry_at {
                        Some(_) => self.settle_pins(),
                        None => Ok(()),
                    };
                    self.report(desk, closed.and(settled).err());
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
            if line.pin_changes != line.pins_settled {
                return Errand::Pins(line.pin_changes);
            }
            if line.is_closing {
                return Errand::Close;
            }
            line = if let Some(left) = self.may_sleep() {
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

    /// Сколько можно спать без новых просьб. Просыпаться самому есть зачем, пока открыт файл, у которого есть срок, и пока ждут отметки.
    /// `None` — незачем.
    fn may_sleep(&self) -> Option<Duration> {
        let length = self.settings.segment_length;
        let current = self.current.as_ref();
        let of_file = current.map(|current| length.saturating_sub(current.opened.elapsed()));
        let retry_at = self.pins_retry_at;
        let of_pins = retry_at.map(|at| at.saturating_duration_since(Instant::now()));
        of_file.into_iter().chain(of_pins).min()
    }

    /// Пропущенное из-за полной очереди, о чём ещё не сказано в файле.
    fn take_skipped(&mut self, desk: &Desk) {
        if let Some((records, period)) = desk.line().skipped.take() {
            self.run.missed.add(period);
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
            self.run.missed.add(parcel.period);
            // Пропала глава о сбережённом — сказать об этом надо сейчас, а не после отдыха. Отметки она уже не требует, и носителю это стоит
            // самое большее одной попытки ради тех, кто свою ещё ждёт. Откажет папка — о ней сказал тот отказ, после которого отдыхают.
            if self.awaits_news_of_kept() {
                let _known_trouble = self.settle_pins();
            }
            (Err(self.rests_because), None)
        } else {
            let written = self.write(Some(&parcel));
            if written.is_err() {
                self.run.missed.add(parcel.period);
            }
            // Закрепить можно и то, чего ещё не записали: файл о нём появился только что. А не поместилась глава — отметки
            // нужны тому, что уже лежит: папку она могла и открыть.
            let settled = self.settle_pins();
            match written {
                Ok(written) => (Ok(written), settled.err()),
                Err(trouble) => {
                    let reason = match &trouble {
                        Trouble::QuotaHeld => LossReason::QuotaReached,
                        Trouble::FolderBusy => LossReason::FolderBusy,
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
        let losses = self.losses_chapter();
        let losses = losses.as_deref();
        let chapters = losses
            .into_iter()
            .chain(parcel.map(|parcel| &*parcel.content));
        let chapters: Vec<&[u8]> = chapters.collect();
        let sealed = |chapter: &&[u8]| sealed(BlockKind::Chapter, chapter, compression);
        let blocks: Vec<Vec<u8>> = chapters.iter().map(sealed).collect::<io::Result<_>>()?;
        let bytes: u64 = blocks.iter().map(|block| block.len() as u64).sum();
        self.open_storage()?;
        self.close_if_full(bytes)?;
        let opening = match &self.current {
            Some(_) => None,
            None => Some(self.opening()?),
        };
        let opening_bytes = opening.as_ref().map_or(0, |bytes| bytes.len() as u64);
        self.free_room(bytes + opening_bytes)?;
        let result = self.append(opening.as_deref(), &blocks);
        if let Err(error) = result {
            // Файл мог оборваться посреди блока: дописывать в него нельзя, начнём новый.
            self.abandon_current();
            return Err(error.into());
        }
        if let Some(current) = &mut self.current {
            chapters
                .iter()
                .for_each(|chapter| current.telling.add(chapter));
        }
        self.untold.clear();
        Ok(bytes + opening_bytes)
    }

    fn append(&mut self, opening: Option<&[u8]>, blocks: &[Vec<u8>]) -> io::Result<()> {
        if let Some(opening) = opening {
            let number = self.run.next_file.fetch_add(1, Ordering::Relaxed);
            let name = file_name(&self.run.name, FileNumber(number));
            let claimed = self.storage.as_mut().ok_or_else(not_opened)?;
            let sink = match claimed.storage.create(&name) {
                Ok(sink) => sink,
                Err(error) => {
                    // Занятое имя не освободится, сколько ни пробуй: дальше пойдёт следующий номер.
                    if error.kind() != io::ErrorKind::AlreadyExists {
                        self.return_number(number);
                    }
                    return Err(error);
                }
            };
            let current = self.current.insert(Current {
                name,
                number,
                sink,
                bytes: 0,
                has_chapter: false,
                telling: Telling::default(),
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
        current.has_chapter = true;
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
    fn losses_chapter(&self) -> Option<Vec<u8>> {
        let periods = self.untold.iter().map(|loss| loss.during);
        let period = periods.reduce(Period::joined)?;
        let mut chapter = ChapterWriter::default();
        self.untold
            .iter()
            .cloned()
            .for_each(|loss| chapter.lose(loss));
        // О подробности записи эта глава не говорит ничего и рассказу её не убавляет.
        Some(chapter.finish(period, &Levels::everywhere(Level::Trace), &[]))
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

    fn open_storage(&mut self) -> Result<(), Trouble> {
        if self.storage.is_none() {
            let mut storage = self.run.storages.folder(&self.folder)?;
            let Claim::Ours(claim) = storage.claim()? else {
                return Err(Trouble::FolderBusy);
            };
            self.kept = kept_files(&mut *storage, &[])?;
            self.pins = pins::all(&mut *storage)?;
            self.storage = Some(Claimed {
                storage,
                _claim: claim,
            });
            // Папка открылась: отдыхать после прошлого отказа больше незачем.
            self.rests_until = None;
            self.remove_idle_pins();
            self.remove_expired();
        }
        Ok(())
    }

    /// Файла с этим номером не осталось. Номер достаётся следующему: пропуск в нумерации значит, что файл с
    /// записями удалён.
    fn return_number(&self, number: u64) {
        let next = &self.run.next_file;
        // Не вышло — номер уже взял другой приёмник этого запуска: читатель лишний раз скажет о пропаже, но не
        // промолчит о настоящей.
        let _taken_by_other =
            next.compare_exchange(number + 1, number, Ordering::Relaxed, Ordering::Relaxed);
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
        // Без единой главы файл не расскажет ничего, а место в папке занял бы: на полном диске такие
        // копились бы с каждой попыткой.
        let mut empty = None;
        if let Some(current) = self.current.take() {
            empty = (!current.has_chapter).then(|| (current.name.clone(), current.number));
            self.keep(current);
        }
        // Сколько легло на диск на самом деле, знает только хранилище. Не скажет — остаётся свой счёт,
        // он не меньше настоящего.
        if let Some(claimed) = &mut self.storage
            && let Ok(files) = kept_files(&mut *claimed.storage, &self.kept)
        {
            self.kept = files;
        }
        if let Some((name, number)) = empty {
            let place = self.kept.iter().position(|file| file.name == name);
            // Подписи в нём может и не быть, но завели его только что здесь.
            if place.is_none_or(|place| self.remove_certainly_ours(place)) {
                self.return_number(number);
            }
        }
    }

    fn keep(&mut self, current: Current) {
        self.kept.push(Kept {
            name: current.name,
            bytes: current.bytes,
            modified: Some(SystemTime::now()),
            span: Span::Told(current.telling),
        });
    }

    fn used(&self) -> u64 {
        self.kept.iter().map(|file| file.bytes).sum()
    }

    /// Освобождает место под столько байт: удаляет самые старые файлы, кроме закреплённых. Если иначе не
    /// хватает, уступают и файлы фрагментов, закреплённых самим рекордером: ради них запись не встаёт.
    fn free_room(&mut self, more: u64) -> Result<(), Trouble> {
        let current = self.current.as_ref().map_or(0, |current| current.bytes);
        let most = self.settings.quota_bytes;
        for most_held in [Grip::Free, Grip::Loose] {
            let mut index = 0;
            while self.used() + current + more > most && index < self.kept.len() {
                // Не удалился — следующий по старшинству может оказаться сговорчивее.
                if self.grip(index) > most_held || !self.remove(index) {
                    index += 1;
                }
            }
        }
        if self.used() + current + more > most {
            return Err(Trouble::QuotaHeld);
        }
        Ok(())
    }

    /// Стирает файл, если он и сейчас наш: за время работы под его именем могло оказаться чужое. `false` — файл держит кто-то
    /// другой, и он остаётся в счёте: место он занимает.
    fn remove(&mut self, index: usize) -> bool {
        let Some(claimed) = &mut self.storage else {
            return false;
        };
        let name = &self.kept[index].name;
        match is_ours(&mut *claimed.storage, name) {
            Ok(true) => self.remove_certainly_ours(index),
            // Его там уже нет или там уже не он: счёту он больше не принадлежит.
            Ok(false) => {
                self.kept.remove(index);
                true
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                self.kept.remove(index);
                true
            }
            Err(_) => {
                self.stuck.insert(name.clone());
                false
            }
        }
    }

    fn remove_certainly_ours(&mut self, index: usize) -> bool {
        let Some(claimed) = &mut self.storage else {
            return false;
        };
        let name = &self.kept[index].name;
        if claimed.storage.remove(name).is_err() {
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

    fn clear(&mut self) -> Result<(), Trouble> {
        // Стирать нечего — и папку ради этого не заводят.
        if self.storage.is_none() && self.run.storages.folder(&self.folder)?.files()?.is_empty() {
            return Ok(());
        }
        self.open_storage()?;
        self.remove_where(|_| true);
        Ok(())
    }

    /// Удаляет незакреплённые файлы.
    fn remove_where(&mut self, is_unwanted: impl Fn(&Kept) -> bool) {
        let mut index = 0;
        while let Some(file) = self.kept.get(index) {
            let is_removed =
                is_unwanted(file) && self.grip(index) == Grip::Free && self.remove(index);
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
            .and_then(|claimed| claimed.storage.free_bytes());
        let earlier = self.pins.iter();
        let earlier = earlier.filter(|pin| *pin.run() != *self.run.name);
        let kept_before = earlier.map(DiskPin::told).collect();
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
        status.kept_before = kept_before;
        line.marks.clone_from(&self.marks);
        if let Some(failure) = self.mark_failure.take() {
            status.last_failure = Some(failure);
        }
        let lived = self.started.elapsed().as_micros().max(1);
        let permille = self.busy.as_micros() * 1000 / lived;
        status.busy_permille = u32::try_from(permille).unwrap_or(u32::MAX);
        match trouble {
            // Папка уже своя, хотя ни одной главы в неё с тех пор и не пришло.
            None if status.state == DiskState::FolderBusy && self.storage.is_some() => {
                status.state = DiskState::Writing;
            }
            None => {}
            Some(Trouble::QuotaHeld) => status.state = DiskState::QuotaHeld,
            Some(Trouble::FolderBusy) => {
                status.state = DiskState::FolderBusy;
                self.rests_because = LossReason::FolderBusy;
                self.rests_until = Some(Instant::now() + self.settings.retry_after);
            }
            Some(Trouble::Storage(error)) => {
                status.state = match error.kind() {
                    io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded => {
                        DiskState::StorageFull
                    }
                    _ => DiskState::Failed,
                };
                // Только вид: текст ошибки называет полный путь.
                status.last_failure = Some(error.kind().to_string());
                self.rests_because = LossReason::StorageFailed;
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
