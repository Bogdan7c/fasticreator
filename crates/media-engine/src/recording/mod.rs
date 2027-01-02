//! Запись с микрофона в файл.
//!
//! Микрофон и файл — две разные вещи, и у каждой свой поток. Звук карты забирает её собственный вызов и никого не ждёт ([`feed`]); поток микрофона ([`intake`]) складывает его в запас
//! ([`stock`]), а поток записи ([`writer`]) пишет из запаса на диск. Поэтому микрофон закрывается сразу, как велят, а файл дописывается после.
//!
//! Правило одно: сказанное не пропадает ни при какой беде, а если пропало — известно, сколько. Счёт идёт в отсчётах с первого принятого, на месте пропавшего стоит тишина той же длины.
//! Отказал диск — запись продолжается в новом файле, пропало имя — звук берут из открытого файла, упала программа — файл найдёт следующий запуск ([`unfinished`]).
//!
//! У записи известно, в какой момент прозвучал её первый отсчёт: задержка микрофона уже
//! вычтена. По этому моменту дубль встаёт на монтаж ровно туда, где человек говорил.
mod device;
mod draft;
mod feed;
mod intake;
mod microphone;
mod patient;
mod shelf;
#[cfg(any(test, feature = "test-support"))]
pub mod stand;
mod stock;
#[cfg(test)]
mod tests;
mod unfinished;
mod unplaced;
mod wav;
mod writer;

pub use device::MicrophoneSign;
pub use shelf::TakeFolders;
pub use shelf::{is_named_by_us as is_recording_name, is_working as is_unfinished_name};
pub use unfinished::{
    AskLast, Discarded, KnownRecording, LastWord, RecordingSign, Renamed, Search, Unfinished,
    discard, is_recording, look_for_unfinished, restore, set_aside, unfinished_in,
};
#[cfg(any(test, feature = "test-support"))]
pub use unfinished::{leave_restored, leave_unfinished, offered_to_the_next_start, sign_of};
#[cfg(any(test, feature = "test-support"))]
pub use unplaced::holder_dies;
pub use unplaced::{belongs_to, is_settled, is_unplaced, project_of, takes_over};

use crate::{
    error::{EngineError, Result},
    playback::Wake,
    time::MediaTime,
};
use device::Device;
use draft::{Disk, RealDisk};
use feed::Gauge;
use free_place::FileIdentity;
use intake::{FeedMaker, KnownStock};
use patient::{Patience, PatientDisk};
use shelf::{Begun, Shelf};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use writer::Writer;

/// Столбиков волны в секунде записи.
pub const PEAKS_PER_SECOND: u32 = 50;

/// Как писать. Это выбор человека, а движок его только исполняет.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordingRules {
    /// Сколько сказанного держать в памяти, пока диск не отвечает.
    pub stock: Duration,
    /// Как часто велеть диску положить написанное на сам накопитель: столько самое большее пропадёт, если погаснет свет.
    pub confirm_every: Duration,
    /// Сколько от первого отсчёта звука идёт отсчёт перед записью. Человек знает, что его ещё не пишут: сказанным считают только то, что после. Отменённая запись исчезает, пока сказанного
    /// в ней нет.
    pub lead_in: Duration,
    /// Сколько ждать молчащий диск. Дальше он всё равно что отказал: сказанное ложится в новый файл, в другой папке.
    pub disk_answers_within: Duration,
    /// Сколько ждать, пока откроется микрофон.
    pub device_answers_within: Duration,
}

/// Чем запись обрывают со стороны: «слушать больше нельзя». Спрашивает поток микрофона сам, много раз в секунду, поэтому закрывается он и тогда, когда хозяину записи не до него:
/// свёрнутому окну кадров не дают. Сказанное до этого мига дописывается в файл, как после [`Recorder::finish`], а если не сказали ничего, файл исчезает, как после [`Recorder::abandon`].
#[derive(Clone)]
pub struct Cutoff {
    is_due: Arc<dyn Fn() -> bool + Send + Sync>,
    opens_by: Option<Instant>,
}

impl Cutoff {
    /// Обрывать некому: пишут, пока не велят закончить.
    pub fn never() -> Self {
        Self::when(|| false)
    }

    /// `is_due` зовут из потока микрофона: ждать ни окна, ни диска ей нельзя.
    pub fn when(is_due: impl Fn() -> bool + Send + Sync + 'static) -> Self {
        Self {
            is_due: Arc::new(is_due),
            opens_by: None,
        }
    }

    /// Позже этого мига микрофон не включают: до него ждали диска или самого устройства, и то, на чём держалось согласие, устарело. Уже включённого это не касается.
    pub fn opens_by(self, latest: Instant) -> Self {
        Self {
            opens_by: Some(latest),
            ..self
        }
    }

    pub fn is_due(&self) -> bool {
        (self.is_due)()
    }

    /// Последнее слово перед тем, как устройство включат. Спрашивает его тот, кто включает, после всех своих ожиданий.
    pub fn allows_opening(&self) -> Result<()> {
        if self.is_due() {
            return Err(cancelled());
        }
        match self.opens_by {
            Some(latest) if Instant::now() > latest => Err(EngineError::MicrophoneLate),
            _ => Ok(()),
        }
    }
}

/// Файл готового дубля. Обычно он один. Несколько их, когда диск отказал посреди записи: соседние немного заходят друг на друга.
#[derive(Clone, Debug, PartialEq)]
pub struct TakePart {
    pub path: PathBuf,
    /// Сколько от начала записи до первого отсчёта этого файла.
    pub start: MediaTime,
    pub length: MediaTime,
    /// Лежит в папке спасённого, а не в обычной.
    pub is_rescued: bool,
    /// Который это файл: убирают только его, а не того, кто успел встать под его имя.
    pub identity: Option<FileIdentity>,
}

impl TakePart {
    /// Обычный файл в обычной папке.
    #[cfg(any(test, feature = "test-support"))]
    pub fn whole(path: PathBuf, length: MediaTime) -> Self {
        Self {
            identity: FileIdentity::at(&path),
            path,
            start: MediaTime::ZERO,
            length,
            is_rescued: false,
        }
    }

    /// Убирает файл, если под этим именем всё ещё он, а следом и его отметку.
    fn remove(&self) {
        if self.identity.is_some() && FileIdentity::at(&self.path) == self.identity {
            draft::remove(&self.path);
            unplaced::is_settled(&self.path);
        }
    }
}

/// Один ли это файл, как бы к нему ни вели: напрямую или через ссылку. Ходит на диск.
pub fn is_same_file(one: &Path, other: &Path) -> bool {
    let own = FileIdentity::at(one);
    own.is_some() && own == FileIdentity::at(other)
}

/// Сколько сказанного пропало. На этих местах тишина той же длины.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LostSound {
    /// Не поместилось в запас, пока диск не отвечал, или не легло ни в один файл.
    pub by_disk: MediaTime,
    /// Не отдала звуковая карта.
    pub by_card: MediaTime,
}

impl LostSound {
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }

    pub fn whole(&self) -> MediaTime {
        self.by_disk.saturating_add(self.by_card)
    }
}

/// Готовый дубль.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    /// Его файлы по порядку. Хотя бы один есть всегда.
    pub parts: Vec<TakePart>,
    pub length: MediaTime,
    /// Когда прозвучал первый отсчёт.
    pub captured_at: Instant,
    pub lost: LostSound,
    /// Почему запись кончилась раньше просьбы. Записанное до этого сохранено.
    pub interrupted: Option<EngineError>,
}

#[cfg(any(test, feature = "test-support"))]
impl Take {
    /// Обычный дубль: один файл, и ничего не пропало.
    pub fn whole(path: PathBuf, length: MediaTime, captured_at: Instant) -> Self {
        Self {
            parts: vec![TakePart::whole(path, length)],
            length,
            captured_at,
            lost: LostSound::default(),
            interrupted: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecordingPhase {
    /// Микрофон ещё открывается.
    Opening,
    Recording,
    Finished(Take),
    /// Не сохранено ничего. Успели что-то сказать — сколько, говорит [`Recorder::lost`].
    Failed(EngineError),
}

struct Progress {
    phase: RecordingPhase,
    /// Самое громкое место каждого столбика волны, от нуля до единицы.
    peaks: Vec<f32>,
    /// Итог, когда он уже известен.
    lost: Option<LostSound>,
    /// Файлы со звуком, которым не нашлось места.
    left: Vec<PathBuf>,
}

/// Общее у интерфейса, потока микрофона и потока записи.
struct Shared {
    progress: Mutex<Progress>,
    /// Закрыть микрофон и дописать файл.
    stop: AtomicBool,
    /// Человек отменил запись: её файл убирает сам поток, когда допишет.
    is_cancelled: AtomicBool,
    device: Device,
    /// Сколько от первого отсчёта ещё не речь: [`RecordingRules::lead_in`].
    lead_in: Duration,
    /// Сколько ждать молчащий диск.
    patience: Patience,
    /// Программу заканчивают, и до этого мига места ищут снова и снова: [`Recorder::hurries`].
    last_call: Mutex<Option<Instant>>,
    /// Сколько отсчётов от начала уже на накопителе.
    saved: AtomicU64,
    gauge: Arc<Gauge>,
    stock: KnownStock,
    wake: Wake,
    cutoff: Cutoff,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn last_call(&self) -> MutexGuard<'_, Option<Instant>> {
        self.last_call
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Ищут ли место и после того, как отказали все.
    fn tries_to_the_last(&self) -> bool {
        self.last_call().is_some_and(|until| Instant::now() < until)
    }

    /// Пора ли закрывать микрофон: велели закончить или слушать стало нельзя.
    fn must_close(&self) -> bool {
        self.stop.load(Ordering::Acquire) || self.cutoff.is_due()
    }

    /// Можно ли включать: не отменили, не велели закончить, не запретили и не поздно.
    fn may_open(&self) -> Result<()> {
        if self.is_cancelled() || self.stop.load(Ordering::SeqCst) {
            return Err(cancelled());
        }
        self.cutoff.allows_opening()
    }

    /// С какого мига звук — уже сказанное. `None` — микрофон ещё ничего не передал.
    fn speech_since(&self) -> Option<Instant> {
        self.gauge.started()?.checked_add(self.lead_in)
    }

    /// Сказано ли что-нибудь. Судят по тому, что приняла сама карта: до запаса и до файла этот звук мог ещё не дойти, а окно о нём и не знать.
    fn has_speech(&self) -> bool {
        let Some(rate) = self.gauge.sample_rate() else {
            return false;
        };
        let lead_in = self.lead_in.as_secs_f64() * f64::from(rate);
        self.gauge.heard() > lead_in as u64
    }

    /// Отменили, и сказанного в записи нет: файл не нужен.
    fn is_unwanted(&self) -> bool {
        self.is_cancelled() && !self.has_speech()
    }

    fn is_cancelled(&self) -> bool {
        // Один порядок с индикатором на всех: см. [`Recorder::abandon`].
        self.is_cancelled.load(Ordering::SeqCst)
    }

    /// `left` — что осталось под рабочими именами.
    fn ends(&self, phase: RecordingPhase, left: Vec<PathBuf>) {
        self.stop.store(true, Ordering::Release);
        let mut progress = self.lock();
        progress.phase = phase;
        progress.left = left;
        drop(progress);
        // Раньше уборки: она ходит на диск, а тот вправе и не ответить.
        (self.wake)();
        // Отменить могли, пока файл уже ставили на место: тогда отменивший готового ещё не видел.
        if self.is_unwanted() {
            self.discard();
        }
    }

    /// Убирает готовый дубль. Ходит на диск.
    fn discard(&self) {
        let phase = self.lock().phase.clone();
        if let RecordingPhase::Finished(take) = phase {
            take.parts.iter().for_each(TakePart::remove);
        }
    }
}

/// Идущая запись. Отпустили её — микрофон закроется, а файл допишется и останется на диске.
pub struct Recorder {
    shared: Arc<Shared>,
}

impl Recorder {
    /// Пишет системный микрофон в новый файл. Папку заводит и имя выбирает поток записи: диск бывает и медленным.
    pub fn start(folders: TakeFolders, rules: RecordingRules, cutoff: Cutoff, wake: Wake) -> Self {
        let place = (folders, Arc::new(RealDisk) as Arc<dyn Disk>);
        Self::start_with(place, rules, (cutoff, wake), microphone::open)
    }

    /// `open` включает источник звука и отдаёт то, что держит его включённым.
    fn start_with<Source>(
        (folders, disk): (TakeFolders, Arc<dyn Disk>),
        rules: RecordingRules,
        (cutoff, wake): (Cutoff, Wake),
        open: impl FnOnce(FeedMaker) -> Result<(Source, u32)> + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            progress: Mutex::new(Progress {
                phase: RecordingPhase::Opening,
                peaks: Vec::new(),
                lost: None,
                left: Vec::new(),
            }),
            stop: AtomicBool::new(false),
            is_cancelled: AtomicBool::new(false),
            device: Device::default(),
            lead_in: rules.lead_in,
            patience: Patience::of(rules.disk_answers_within),
            last_call: Mutex::new(None),
            saved: AtomicU64::new(0),
            gauge: Arc::default(),
            stock: KnownStock::new(),
            wake,
            cutoff,
        });
        let working = shared.clone();
        let work = move || {
            let disk = PatientDisk::new(disk, working.patience.clone());
            let shelf = Shelf::new(folders, Arc::new(disk));
            let guard = Fallen {
                shared: working.clone(),
                begun: shelf.begun(),
                is_over: false,
            };
            let phase = match record(&working, &shelf, rules, open) {
                Ok(take) => RecordingPhase::Finished(take),
                Err(error) => RecordingPhase::Failed(error),
            };
            let mut left = shelf.begun().left();
            if let RecordingPhase::Finished(take) = &phase {
                // Файл мог остаться под рабочим именем и сам быть дублем: переименовать его не дали.
                left.retain(|own| take.parts.iter().all(|part| part.path != *own));
            }
            guard.comes_to_its_end();
            working.ends(phase, left);
        };
        let spawned = std::thread::Builder::new()
            .name("fasticreator-recording".into())
            .spawn(work);
        if let Err(error) = spawned {
            let error = EngineError::Microphone(error.to_string());
            shared.ends(RecordingPhase::Failed(error), Vec::new());
        }
        Self { shared }
    }

    pub fn phase(&self) -> RecordingPhase {
        self.shared.lock().phase.clone()
    }

    /// Что с микрофоном на самом деле. Просьба закончить его ещё не закрывает: устройство отвечает, когда может, а бывает, что и никогда.
    pub fn microphone(&self) -> MicrophoneSign {
        self.shared.device.sign()
    }

    /// Может ли микрофон слушать. Неизвестно — может.
    pub fn is_microphone_open(&self) -> bool {
        self.microphone().is_lit()
    }

    /// Тот же знак отдельно от записи: смотреть на него можно из любого потока и после неё.
    pub fn light(&self) -> impl Fn() -> MicrophoneSign + Send + Sync + use<> {
        let shared = Arc::clone(&self.shared);
        move || shared.device.sign()
    }

    /// Есть ли в записи сказанное: звук после отсчёта. Есть — её заканчивают и хранят, а не отменяют.
    pub fn has_speech(&self) -> bool {
        self.shared.has_speech()
    }

    /// То же для чужих потоков.
    pub fn speech(&self) -> impl Fn() -> bool + Send + Sync + use<> {
        let shared = Arc::clone(&self.shared);
        move || shared.has_speech()
    }

    /// Когда кончился отсчёт, по часам самого микрофона. `None` — он ещё ничего не передал.
    pub fn speech_since(&self) -> Option<Instant> {
        self.shared.speech_since()
    }

    /// Сколько записанного есть только в памяти: закроется программа — его не станет. `None` — беречь нечего: запись кончилась, или в ней ничего не сказано и уже не скажут. Ноль — всё на
    /// накопителе, но дубля ещё нет.
    pub fn unsaved(&self) -> Option<MediaTime> {
        let is_over = !matches!(
            self.phase(),
            RecordingPhase::Opening | RecordingPhase::Recording
        );
        // Пока устройство слышит, последнее слово может ещё лежать у карты: неизвестное не считают сохранённым. Спрашивают об этом раньше, чем о сказанном: слушать перестают, когда всё уже
        // посчитано.
        let may_hear_more = self.shared.device.may_be_heard();
        if is_over || !(may_hear_more || self.shared.has_speech()) {
            return None;
        }
        let saved = self.shared.saved.load(Ordering::Acquire);
        let left = self.shared.gauge.heard().saturating_sub(saved);
        let rate = self.shared.gauge.sample_rate();
        Some(rate.map_or(MediaTime::ZERO, |rate| {
            MediaTime::from_samples(left as i64, rate)
        }))
    }

    /// Сколько сказанного уже пропало.
    pub fn lost(&self) -> LostSound {
        if let Some(lost) = self.shared.lock().lost {
            return lost;
        }
        let Some(rate) = self.shared.gauge.sample_rate() else {
            return LostSound::default();
        };
        let spilled = self.shared.stock.get().map_or(0, |stock| stock.spilled());
        LostSound {
            by_disk: MediaTime::from_samples(spilled as i64, rate),
            by_card: MediaTime::from_samples(self.shared.gauge.lost() as i64, rate),
        }
    }

    /// Файлы со сказанным, которым не нашлось места: дубля из них не вышло, но они целы и ждут под рабочими именами. Известно, когда запись кончилась.
    pub fn left(&self) -> Vec<PathBuf> {
        self.shared.lock().left.clone()
    }

    /// Столбики волны, начиная с номера `known`.
    pub fn peaks_after(&self, known: usize) -> Vec<f32> {
        let progress = self.shared.lock();
        progress.peaks.get(known..).unwrap_or_default().to_vec()
    }

    /// Просит закончить. Дубль появится в [`Recorder::phase`], когда допишется файл.
    pub fn finish(&self) {
        self.shared.stop.store(true, Ordering::SeqCst);
    }

    /// Программа доживает до `until`, и спросить человека больше нельзя. Молчащий диск ждут теперь не дольше `disk_answers_within`, и того, кто уже ждёт, это тоже касается. А отказ
    /// всех мест записи не кончает: сдаваться раньше срока незачем, и места перебирают заново, пока он не вышел.
    pub fn hurries(&self, disk_answers_within: Duration, until: Instant) {
        self.shared.patience.shortens(disk_answers_within);
        *self.shared.last_call() = Some(until);
    }

    /// Человек отменил запись: она уходит вместе с файлом, если в ней так ничего и не сказали. Сказали — она кончается, как после [`Self::finish`]: дубль в [`Self::phase`] об этом и
    /// говорит. Ждать не заставляет: микрофон может включаться и секунду, и дольше, а диск — думать.
    ///
    /// Открытый микрофон при этом ещё открыт, и говорит об этом только [`Self::is_microphone_open`]. Закрытый уже не включится: поток микрофона сперва зажигает индикатор, а потом
    /// спрашивает об отмене, здесь порядок обратный, и хотя бы один из двоих другого увидит.
    pub fn abandon(&self) {
        self.shared.is_cancelled.store(true, Ordering::SeqCst);
        self.finish();
        // Файл уже на месте, и поток записи на него больше не посмотрит.
        if !matches!(self.phase(), RecordingPhase::Finished(_)) || !self.shared.is_unwanted() {
            return;
        }
        let cleaning = std::thread::Builder::new().name("fasticreator-recording".into());
        let shared = self.shared.clone();
        if let Err(error) = cleaning.spawn(move || shared.discard()) {
            eprintln!("Ненужную запись голоса убрать некому: {error}");
        }
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.finish();
        // Микрофон ещё не включился: беречь нечего.
        if self.phase() == RecordingPhase::Opening {
            self.shared.is_cancelled.store(true, Ordering::SeqCst);
        }
    }
}

/// Поток записи упал: микрофон закрывают, а о беде говорят. Файл остаётся под рабочим именем, его найдёт следующий запуск.
struct Fallen {
    shared: Arc<Shared>,
    begun: Begun,
    /// Поток дошёл до конца сам.
    is_over: bool,
}

impl Fallen {
    fn comes_to_its_end(mut self) {
        self.is_over = true;
    }
}

impl Drop for Fallen {
    fn drop(&mut self) {
        if self.is_over {
            return;
        }
        let error = EngineError::Microphone("запись оборвалась".into());
        let left = self.begun.left();
        self.shared.ends(RecordingPhase::Failed(error), left);
    }
}

fn cancelled() -> EngineError {
    EngineError::Microphone("запись отменена".into())
}

/// Тело потока записи.
fn record<Source>(
    shared: &Arc<Shared>,
    shelf: &Shelf,
    rules: RecordingRules,
    open: impl FnOnce(FeedMaker) -> Result<(Source, u32)> + Send + 'static,
) -> Result<Take> {
    // Класть некуда — микрофон не включают вовсе.
    let draft = first_draft(shelf)?;
    if shared.is_cancelled() {
        draft.remove();
        return Err(cancelled());
    }
    let (ready, opened) = mpsc::channel();
    let own = shared.clone();
    let spawned = std::thread::Builder::new()
        .name("fasticreator-microphone".into())
        .spawn(move || {
            let limits = (rules.stock, rules.device_answers_within);
            intake::listen(&own, limits, open, &ready);
        });
    let opened = match spawned {
        // Срок открытия держит сам поток микрофона: он никого не ждёт и отвечает всегда.
        Ok(_) => opened.recv().unwrap_or_else(|_| Err(cancelled())),
        Err(error) => Err(EngineError::Microphone(error.to_string())),
    };
    let opened = match opened {
        Ok(opened) => opened,
        Err(error) => {
            draft.remove();
            return Err(error);
        }
    };
    shared.lock().phase = RecordingPhase::Recording;
    (shared.wake)();
    let writer = Writer {
        shelf,
        shared,
        stock: &opened.stock,
        rules,
        sample_rate: opened.sample_rate,
    };
    let written = writer.run(draft);
    let captured_at = shared.gauge.started();
    let nothing = || EngineError::Microphone("микрофон ничего не передал".into());
    if shared.is_unwanted() || written.is_empty() {
        let why = written.why().cloned();
        written.remove();
        let is_cancelled = shared.is_cancelled();
        return Err(if is_cancelled {
            cancelled()
        } else {
            why.unwrap_or_else(nothing)
        });
    }
    let saved = written.settle(shelf, opened.sample_rate);
    let time = |samples: u64| MediaTime::from_samples(samples as i64, opened.sample_rate);
    let by_card = shared.gauge.lost().min(saved.lost);
    let lost = LostSound {
        by_disk: time(saved.lost - by_card),
        by_card: time(by_card),
    };
    shared.lock().lost = Some(lost);
    if saved.parts.is_empty() {
        return Err(saved.interrupted.unwrap_or_else(nothing));
    }
    Ok(Take {
        parts: saved.parts,
        length: saved.length,
        // Первый отсчёт есть, значит, есть и его время. Без него дубль не с чем было бы сверить, но звук важнее.
        captured_at: captured_at.unwrap_or_else(Instant::now),
        lost,
        interrupted: saved.interrupted,
    })
}

/// Рабочий файл в первой же папке, где его дают завести.
fn first_draft(shelf: &Shelf) -> Result<draft::Draft> {
    let mut why = None;
    for folder in shelf.folders() {
        match shelf.begin_in(&folder) {
            Ok(draft) => return Ok(draft),
            Err(error) => why = why.or(Some(error)),
        }
    }
    Err(why.unwrap_or_else(cancelled))
}
