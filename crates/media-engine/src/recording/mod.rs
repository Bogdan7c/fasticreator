//! Запись с микрофона в файл. Звук карты забирает её собственный поток, на диск пишет наш,
//! а интерфейс только спрашивает, как дела.
//!
//! У записи известно, в какой момент прозвучал её первый отсчёт: задержка микрофона уже
//! вычтена. По этому моменту дубль встаёт на монтаж ровно туда, где человек говорил.
mod feed;
mod microphone;
mod tape;
#[cfg(test)]
mod tests;
mod wav;

use crate::{
    error::{EngineError, Result},
    playback::Wake,
    time::MediaTime,
};
use feed::{Feed, Gauge};
use rtrb::RingBuffer;
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use tape::Tape;

/// Столбиков волны в секунде записи.
pub const PEAKS_PER_SECOND: u32 = 50;
/// Запас на заминку диска. Что не поместилось, заменит тишина той же длины.
const BUFFER_SECONDS: usize = 10;
/// Как часто забирать звук из буфера.
const DRAIN_INTERVAL: Duration = Duration::from_millis(10);

/// Готовый дубль.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub path: PathBuf,
    pub length: MediaTime,
    /// Когда прозвучал первый отсчёт файла.
    pub captured_at: Instant,
    /// Почему запись кончилась раньше просьбы. Записанное до этого сохранено.
    pub interrupted: Option<EngineError>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecordingPhase {
    /// Микрофон ещё открывается.
    Opening,
    Recording,
    Finished(Take),
    /// Не записано ничего, файла нет.
    Failed(EngineError),
}

struct Progress {
    phase: RecordingPhase,
    /// Самое громкое место каждого столбика волны, от нуля до единицы.
    peaks: Vec<f32>,
}

/// Общее у интерфейса и потока записи.
struct Shared {
    progress: Mutex<Progress>,
    stop: AtomicBool,
    /// Запись не нужна: её файл удаляет сам поток, когда микрофон его отпустит.
    abandoned: AtomicBool,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Progress> {
        self.progress.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Идущая запись. Уходя, дописывает файл и оставляет его на диске.
pub struct Recorder {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Recorder {
    /// Пишет системный микрофон в новый файл. Где ему быть, `place` отвечает в потоке записи: папка бывает и на медленном диске. Готовый файл не перезаписывается.
    pub fn start(place: impl FnOnce() -> Result<PathBuf> + Send + 'static, wake: Wake) -> Self {
        Self::start_with(place, wake, microphone::open)
    }

    /// `open` включает источник звука и отдаёт то, что держит его включённым.
    fn start_with<Source>(
        place: impl FnOnce() -> Result<PathBuf> + Send + 'static,
        wake: Wake,
        open: impl FnOnce(FeedMaker) -> Result<(Source, u32)> + Send + 'static,
    ) -> Self {
        let shared = Arc::new(Shared {
            progress: Mutex::new(Progress {
                phase: RecordingPhase::Opening,
                peaks: Vec::new(),
            }),
            stop: AtomicBool::new(false),
            abandoned: AtomicBool::new(false),
        });
        let working = shared.clone();
        let work = move || {
            let phase = match record(&working, place, &wake, open) {
                Ok(take) => RecordingPhase::Finished(take),
                Err(error) => RecordingPhase::Failed(error),
            };
            working.lock().phase = phase;
            wake();
        };
        let spawned = std::thread::Builder::new()
            .name("fasticreator-recording".into())
            .spawn(work);
        let thread = match spawned {
            Ok(thread) => Some(thread),
            Err(error) => {
                let error = EngineError::Microphone(error.to_string());
                shared.lock().phase = RecordingPhase::Failed(error);
                None
            }
        };
        Self { shared, thread }
    }

    pub fn phase(&self) -> RecordingPhase {
        self.shared.lock().phase.clone()
    }

    /// Столбики волны, начиная с номера `known`.
    pub fn peaks_after(&self, known: usize) -> Vec<f32> {
        let progress = self.shared.lock();
        progress.peaks.get(known..).unwrap_or_default().to_vec()
    }

    /// Просит закончить. Дубль появится в [`Recorder::phase`], когда допишется файл.
    pub fn finish(&self) {
        self.shared.stop.store(true, Ordering::Release);
    }
}

impl Recorder {
    /// Бросает запись вместе с файлом, ничего не дожидаясь: микрофон может включаться и секунду, и дольше, а диск — думать. Зовут, только когда в ней нечего беречь.
    pub fn abandon(mut self) {
        self.shared.abandoned.store(true, Ordering::Release);
        // Без владельца поток закончит сам.
        self.thread = None;
        // Файл уже дописан, и поток записи на него больше не посмотрит.
        let RecordingPhase::Finished(take) = self.phase() else {
            return;
        };
        let cleaning = std::thread::Builder::new().name("fasticreator-recording".into());
        let discard = move || {
            if let Err(error) = std::fs::remove_file(&take.path) {
                eprintln!("Не удалось убрать {}: {error}", take.path.display());
            }
        };
        if let Err(error) = cleaning.spawn(discard) {
            eprintln!("Ненужную запись голоса убрать некому: {error}");
        }
    }

    /// Больше не ждёт запись: она заканчивает сама и оставляет файл на диске. Так её отпускают, когда диск не отвечает, а ждать дальше нельзя.
    pub fn leave(mut self) {
        self.finish();
        self.thread = None;
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.finish();
        // Микрофон ещё не включился: писать нечего, а ждать его пришлось бы неизвестно сколько.
        if self.phase() == RecordingPhase::Opening {
            self.shared.abandoned.store(true, Ordering::Release);
            self.thread = None;
        }
        if let Some(thread) = self.thread.take() {
            // Паника потока уже напечатана; при закрытии с ней ничего не сделать.
            let _ = thread.join();
        }
    }
}

/// Готовит приёмник звука, когда у источника уже известна частота.
struct FeedMaker {
    gauge: Arc<Gauge>,
    consumer: std::sync::mpsc::Sender<rtrb::Consumer<f32>>,
}

impl FeedMaker {
    fn feed(&self, sample_rate: u32, channels: u16) -> Feed {
        let (producer, consumer) = RingBuffer::new(sample_rate as usize * BUFFER_SECONDS);
        // Получатель ждёт в этом же потоке и до нас никуда не денется.
        let _ = self.consumer.send(consumer);
        Feed::new(producer, self.gauge.clone(), sample_rate, channels)
    }
}

fn abandoned() -> EngineError {
    EngineError::Microphone("запись отменена".into())
}

/// Тело потока записи.
fn record<Source>(
    shared: &Shared,
    place: impl FnOnce() -> Result<PathBuf>,
    wake: &Wake,
    open: impl FnOnce(FeedMaker) -> Result<(Source, u32)>,
) -> Result<Take> {
    // Класть некуда — микрофон не включают вовсе.
    let path = place()?;
    if shared.abandoned.load(Ordering::Acquire) {
        return Err(abandoned());
    }
    let gauge = Arc::new(Gauge::default());
    let (sender, receiver) = std::sync::mpsc::channel();
    let maker = FeedMaker {
        gauge: gauge.clone(),
        consumer: sender,
    };
    let (source, sample_rate) = open(maker)?;
    if shared.abandoned.load(Ordering::Acquire) {
        return Err(abandoned());
    }
    let mut consumer = receiver
        .try_recv()
        .map_err(|_| EngineError::Microphone("источник не дал звука".into()))?;
    let mut tape = Tape::create(path, sample_rate)?;
    shared.lock().phase = RecordingPhase::Recording;
    wake();

    let mut interrupted = None;
    while interrupted.is_none() && !shared.stop.load(Ordering::Acquire) {
        std::thread::sleep(DRAIN_INTERVAL);
        interrupted = gauge.failure();
        if let Err(error) = drain(&mut consumer, &mut tape, shared) {
            interrupted = Some(error);
        }
    }
    // Источник выключается первым: после него в буфере остаётся только хвост.
    drop(source);
    if let Err(error) = drain(&mut consumer, &mut tape, shared) {
        interrupted.get_or_insert(error);
    }
    if shared.abandoned.load(Ordering::Acquire) {
        tape.discard();
        return Err(abandoned());
    }
    let Some(captured_at) = gauge.started() else {
        tape.discard();
        return Err(interrupted
            .unwrap_or_else(|| EngineError::Microphone("микрофон ничего не передал".into())));
    };
    tape.finish(captured_at, interrupted)
}

fn drain(consumer: &mut rtrb::Consumer<f32>, tape: &mut Tape, shared: &Shared) -> Result<()> {
    let ready = consumer.slots();
    let Ok(chunk) = consumer.read_chunk(ready) else {
        return Ok(());
    };
    let (first, second) = chunk.as_slices();
    let written = tape.write(first).and_then(|()| tape.write(second));
    chunk.commit_all();
    let fresh = tape.take_peaks();
    if !fresh.is_empty() {
        shared.lock().peaks.extend(fresh);
    }
    written
}
