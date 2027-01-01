//! Файлы, которые скоро понадобятся, открываются в своём потоке.
//!
//! Открыть файл мало: до нужного кадра декодер идёт от ближайшего опорного, и для 8K это полсекунды.
//! В потоке рисования такая работа съедала кадры прямо перед склейкой.
use super::{ClipPath, readers::Reading};
use crate::{
    decode::video::VideoReader,
    error::Result,
    journal::{self, Opening},
    time::MediaTime,
    timeline::is_among,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread::JoinHandle,
};
use trace::FrameTrace;

struct Order {
    clip: ClipPath,
    file: PathBuf,
    /// Кадр, который покажут первым.
    at: MediaTime,
    reading: Reading,
    opening: Opening,
}

/// Файл, который уже стоит на своём первом кадре.
pub(super) struct Opened {
    pub(super) clip: ClipPath,
    pub(super) file: PathBuf,
    pub(super) reading: Reading,
    /// Ошибка повторится при показе, и там она попадёт в сведения о кадре.
    pub(super) reader: Result<VideoReader>,
}

struct Desk {
    /// Пусто только внутри `Drop`: так поток узнаёт, что работы больше не будет.
    orders: Option<Sender<Order>>,
    opened: Receiver<Opened>,
    thread: Option<JoinHandle<()>>,
}

/// Поток заводится с первой просьбой: рендеру экспорта он не нужен.
#[derive(Default)]
pub(super) struct Opener {
    desk: Option<Desk>,
    /// Что ещё открывается.
    waiting: Vec<Awaited>,
}

/// Чей файл открывается, какой и под каким номером об этом пишут.
struct Awaited {
    clip: ClipPath,
    file: PathBuf,
    opening: Opening,
    /// Файл переписали, пока его открывали: открытое уже никому не показать.
    is_outdated: bool,
}

impl Opener {
    /// Просит открыть файл. Второй раз об одном и том же не просит. `ordered_by` — за каким кадром об этом вспомнили.
    pub(super) fn open(
        &mut self,
        clip: &[u64],
        file: &Path,
        at: MediaTime,
        reading: Reading,
        ordered_by: FrameTrace,
    ) {
        if self.is_opening(clip) {
            return;
        }
        if self.desk.is_none() {
            match Desk::start() {
                Ok(desk) => self.desk = Some(desk),
                // Файл откроется при показе: с заминкой, но откроется.
                Err(error) => return eprintln!("Поток открытия файлов не запущен: {error}"),
            }
        }
        let opening = Opening::ordered_by(ordered_by);
        let order = Order {
            clip: clip.to_vec(),
            file: file.to_owned(),
            at,
            reading,
            opening,
        };
        let orders = self.desk.as_ref().and_then(|desk| desk.orders.as_ref());
        if orders.is_some_and(|orders| orders.send(order).is_ok()) {
            self.waiting.push(Awaited {
                clip: clip.to_vec(),
                file: file.to_owned(),
                opening,
                is_outdated: false,
            });
        }
    }

    pub(super) fn is_opening(&self, clip: &[u64]) -> bool {
        self.waiting.iter().any(|awaited| awaited.clip == clip)
    }

    /// Эти файлы теперь другие. Открытие уже идёт, и прервать его нечем: его итог выбросят.
    pub(super) fn forget_files(&mut self, replaced: &[PathBuf]) {
        for awaited in &mut self.waiting {
            awaited.is_outdated |= is_among(replaced, &awaited.file);
        }
    }

    #[cfg(test)]
    pub(super) const fn is_busy(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Открывшееся с прошлого раза. Не ждёт.
    pub(super) fn ready(&mut self) -> Vec<Opened> {
        let Some(desk) = &self.desk else {
            return Vec::new();
        };
        let opened: Vec<_> = desk.opened.try_iter().collect();
        self.taken(opened)
    }

    /// Ждёт файл клипа, если он уже открывается: второй раз открывать его дольше. Вместе с ним
    /// отдаёт всё, что открылось раньше. `frame` — кадр, который из-за этого стоит.
    pub(super) fn wait_for(&mut self, clip: &[u64], file: &Path, frame: FrameTrace) -> Vec<Opened> {
        let mut waiting = self.waiting.iter();
        let ours = waiting
            .find(|awaited| awaited.clip == clip && awaited.file == file && !awaited.is_outdated);
        let Some(ours) = ours else {
            return Vec::new();
        };
        let waited = ours.opening.wait(frame, clip);
        let mut opened = Vec::new();
        if let Some(desk) = &self.desk {
            // Конец канала значит, что поток упал: тогда файл откроется обычным путём.
            for one in &desk.opened {
                let is_last = one.clip == clip;
                opened.push(one);
                if is_last {
                    break;
                }
            }
        }
        waited.end();
        let opened = self.taken(opened);
        self.waiting.retain(|awaited| awaited.clip != clip);
        opened
    }

    /// Из открывшегося — то, что ещё можно показать. Остального больше не ждут.
    fn taken(&mut self, mut opened: Vec<Opened>) -> Vec<Opened> {
        let has_come = |clip: &ClipPath| opened.iter().any(|one| one.clip == *clip);
        let come = self.waiting.extract_if(.., |own| has_come(&own.clip));
        let come: Vec<Awaited> = come.collect();
        opened.retain(|one| {
            let mut own = come.iter().filter(|own| own.clip == one.clip);
            !own.any(|own| own.is_outdated)
        });
        opened
    }
}

impl Desk {
    fn start() -> std::io::Result<Self> {
        let (orders, incoming) = channel();
        let (reply, opened) = channel();
        let work = move || {
            trace::name_thread(&journal::OPENING_THREAD);
            for order in incoming {
                #[cfg(any(test, feature = "test-support"))]
                crate::faults::idle_before_opening();
                if reply.send(open(order)).is_err() {
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new()
            .name("fasticreator-opener".into())
            .spawn(work)?;
        Ok(Self {
            orders: Some(orders),
            opened,
            thread: Some(thread),
        })
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.orders = None;
        if let Some(thread) = self.thread.take() {
            // Декодеры обязаны закрыться раньше видеокарты. Паника потока уже напечатана.
            let _ = thread.join();
        }
    }
}

fn open(order: Order) -> Opened {
    let Order {
        clip,
        file,
        at,
        reading,
        opening,
    } = order;
    let opening = opening.begin(&clip);
    let reader = reading.open(&file).and_then(|mut reader| {
        // Кадр остаётся у читателя: показ возьмёт его сразу.
        reader.frame_at(at.max(MediaTime::ZERO))?;
        Ok(reader)
    });
    opening.end();
    Opened {
        clip,
        file,
        reading,
        reader,
    }
}
