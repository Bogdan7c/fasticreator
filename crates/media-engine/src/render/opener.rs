//! Файлы, которые скоро понадобятся, открываются в своём потоке.
//!
//! Открыть файл мало: до нужного кадра декодер идёт от ближайшего опорного, и для 8K это полсекунды.
//! В потоке рисования такая работа съедала кадры прямо перед склейкой.
use super::{ClipPath, readers::Reading};
use crate::{decode::video::VideoReader, error::Result, time::MediaTime};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, Sender, channel},
    thread::JoinHandle,
};

struct Order {
    clip: ClipPath,
    file: PathBuf,
    /// Кадр, который покажут первым.
    at: MediaTime,
    reading: Reading,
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
    /// Что ещё открывается: чей файл и какой.
    waiting: Vec<(ClipPath, PathBuf)>,
}

impl Opener {
    /// Просит открыть файл. Второй раз об одном и том же не просит.
    pub(super) fn open(&mut self, clip: &[u64], file: &Path, at: MediaTime, reading: Reading) {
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
        let order = Order {
            clip: clip.to_vec(),
            file: file.to_owned(),
            at,
            reading,
        };
        let orders = self.desk.as_ref().and_then(|desk| desk.orders.as_ref());
        if orders.is_some_and(|orders| orders.send(order).is_ok()) {
            self.waiting.push((clip.to_vec(), file.to_owned()));
        }
    }

    pub(super) fn is_opening(&self, clip: &[u64]) -> bool {
        self.waiting.iter().any(|(waiting, _)| waiting == clip)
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
        self.forget(&opened);
        opened
    }

    /// Ждёт файл клипа, если он уже открывается: второй раз открывать его дольше. Вместе с ним
    /// отдаёт всё, что открылось раньше.
    pub(super) fn wait_for(&mut self, clip: &[u64], file: &Path) -> Vec<Opened> {
        let is_ours = |(waiting, path): &(ClipPath, PathBuf)| waiting == clip && path == file;
        if !self.waiting.iter().any(is_ours) {
            return Vec::new();
        }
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
        self.forget(&opened);
        self.waiting.retain(|(waiting, _)| waiting != clip);
        opened
    }

    fn forget(&mut self, opened: &[Opened]) {
        let has_come = |clip: &ClipPath| opened.iter().any(|one| one.clip == *clip);
        self.waiting.retain(|(clip, _)| !has_come(clip));
    }
}

impl Desk {
    fn start() -> std::io::Result<Self> {
        let (orders, incoming) = channel();
        let (reply, opened) = channel();
        let work = move || {
            for order in incoming {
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
    } = order;
    let reader = reading.open(&file).and_then(|mut reader| {
        // Кадр остаётся у читателя: показ возьмёт его сразу.
        reader.frame_at(at.max(MediaTime::ZERO))?;
        Ok(reader)
    });
    Opened {
        clip,
        file,
        reading,
        reader,
    }
}
