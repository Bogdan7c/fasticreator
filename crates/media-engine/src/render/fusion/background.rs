//! Второй поток, который собирает склеенные шейдеры, пока кадры рисуются по-старому.
use super::{
    Key,
    program::{Program, Recipe},
};
use gpu::Gpu;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::JoinHandle,
};

struct Request {
    key: Key,
    edition: u64,
    recipe: Recipe,
}

pub(super) struct Built {
    pub(super) key: Key,
    /// Редакция текстов, по которой собирали.
    pub(super) edition: u64,
    pub(super) recipe: Recipe,
    pub(super) result: gpu::Result<Program>,
}

pub(super) struct Background {
    /// `None` только внутри `Drop`: закрытая очередь останавливает поток.
    requests: Option<mpsc::Sender<Request>>,
    finished: mpsc::Receiver<Built>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Background {
    pub(super) fn start(gpu: Gpu) -> std::io::Result<Self> {
        let (requests, queue) = mpsc::channel::<Request>();
        let (answers, finished) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new()
            .name("shader-builder".into())
            .spawn(move || {
                for request in queue {
                    if stopped.load(Ordering::Relaxed) {
                        return;
                    }
                    let built = Built {
                        result: request.recipe.compile(&gpu),
                        key: request.key,
                        edition: request.edition,
                        recipe: request.recipe,
                    };
                    if answers.send(built).is_err() {
                        return;
                    }
                }
            })?;
        Ok(Self {
            requests: Some(requests),
            finished,
            stop,
            thread: Some(thread),
        })
    }

    pub(super) fn request(&self, key: Key, edition: u64, recipe: Recipe) {
        let request = Request {
            key,
            edition,
            recipe,
        };
        if let Some(requests) = &self.requests
            && requests.send(request).is_err()
        {
            eprintln!("Поток сборки шейдеров остановился: эффекты рисуются по одному");
        }
    }

    /// Очередной готовый шейдер. Не ждёт.
    pub(super) fn take(&self) -> Option<Built> {
        self.finished.try_recv().ok()
    }
}

impl Drop for Background {
    /// Дожидается потока: иначе он работал бы с драйвером, пока программа уже закрывается.
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.requests = None;
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            eprintln!("Поток сборки шейдеров завершился с ошибкой");
        }
    }
}
