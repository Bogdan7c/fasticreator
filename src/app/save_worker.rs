//! Фоновая запись файла проекта.
//!
//! Файл пишется в отдельном потоке: большой проект не должен морозить окно, а состояние
//! «идёт запись» обязано быть настоящим, а не мгновенным. Поток один и живёт вместе с приложением:
//! задания приходят по очереди, ответы (успех или отказ) возвращаются метками записи, чтобы
//! запоздалый ответ не отметил сохранённым более свежий документ.
//!
//! Что попадает в поток: путь и снимок документа. Что не попадает: сам владелец документа —
//! он остаётся в потоке интерфейса, и запись его не касается.

// Импортируем каналы: очередь заданий и очередь ответов.
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, channel, sync_channel};
// Импортируем поток: запись идёт вне кадра интерфейса.
use std::thread::JoinHandle;
// Импортируем системное время: время успешной записи приходит от исполнителя.
use std::time::SystemTime;

// Импортируем исполнителя записи и саму начатую запись: снимок и место в ней уже вместе.
use crate::project_file::ProjectWriter;
use crate::session::project::{Saving, StoreError};

/// Сколько заданий помещается в очереди. Двух сохранений сразу приложение не запускает, но пока дописывается счёт номеров,
/// человек вправе сохранить и сам.
const JOB_QUEUE_CAPACITY: usize = 2;

/// Ответ фоновой записи: чем кончилась начатая запись. Прежний файл при отказе цел.
pub struct WriteOutcome {
    pub saving: Saving,
    /// Время успешной записи приходит от исполнителя.
    pub stored: Result<SystemTime, StoreError>,
}

/// Задание не приняли: прежняя запись ещё не забрана приложением или поток уже закрыт. Начатую запись отдают обратно.
pub struct NotTaken(pub Box<Saving>);

// Фоновая запись файла проекта: поток, очередь заданий и очередь ответов.
pub struct SaveWorker {
    // Очередь заданий: `None` означает, что поток уже закрывается.
    jobs: Option<SyncSender<Saving>>,
    // Очередь ответов: приложение забирает их каждый кадр.
    outcomes: Receiver<WriteOutcome>,
    // Поток записи: он заканчивается вместе с приложением.
    thread: Option<JoinHandle<()>>,
}

// Реализация фоновой записи.
impl SaveWorker {
    // Запускаем рабочий поток с заданным исполнителем записи.
    pub fn start(
        // Исполнитель записи: настоящий файл или подставной в тестах.
        writer: Box<dyn ProjectWriter>,
    ) -> Self {
        // Очередь заданий ограничена: лишняя запись получает честный отказ.
        let (jobs, incoming) = sync_channel::<Saving>(JOB_QUEUE_CAPACITY);
        // Очередь ответов не ограничена: ответы крошечные, а поток не должен ждать читателя.
        let (outgoing, outcomes) = channel::<WriteOutcome>();
        // Запускаем поток записи.
        let thread = std::thread::Builder::new()
            // Имя потока видно в отладчике и профилировщике.
            .name("fasticreator-save".to_string())
            // Поток владеет исполнителем записи и очередями.
            .spawn(move || worker_loop(writer.as_ref(), &incoming, &outgoing))
            // Отказ запуска потока — исключительный случай: без записи приложение бесполезно.
            .expect("поток записи проекта не запустился");
        // Отдаём готового исполнителя фоновой записи.
        Self {
            // Очередь заданий.
            jobs: Some(jobs),
            // Очередь ответов.
            outcomes,
            // Поток записи.
            thread: Some(thread),
        }
    }

    // Отдаём задание на запись.
    pub fn submit(&self, saving: Saving) -> Result<(), NotTaken> {
        // Работаем только с живой очередью.
        let Some(jobs) = self.jobs.as_ref() else {
            // Приложение уже закрывает запись.
            return Err(NotTaken(Box::new(saving)));
        };
        // Пробуем положить задание, не дожидаясь освобождения очереди.
        jobs.try_send(saving).map_err(|error| match error {
            TrySendError::Full(saving) | TrySendError::Disconnected(saving) => {
                NotTaken(Box::new(saving))
            }
        })
    }

    // Забираем готовый ответ, если он уже есть.
    pub fn poll(&mut self) -> Option<WriteOutcome> {
        // Ответы приходят по одному; пустая очередь — обычное дело.
        match self.outcomes.try_recv() {
            // Отдаём готовый ответ.
            Ok(outcome) => Some(outcome),
            // Ответов пока нет.
            Err(TryRecvError::Empty) => None,
            // Поток закончился: новых ответов не будет.
            Err(TryRecvError::Disconnected) => None,
        }
    }
}

// Уборка: рабочий поток не должен переживать приложение.
impl Drop for SaveWorker {
    // Закрываем очередь заданий и дожидаемся потока.
    fn drop(&mut self) {
        // Закрываем очередь: после этого поток заканчивает текущую запись и выходит.
        self.jobs.take();
        // Ждём завершения потока, чтобы файл не писался после закрытия окна.
        if let Some(thread) = self.thread.take() {
            // Ошибку ожидания сообщать некому: приложение закрывается.
            let _ = thread.join();
        }
    }
}

// Цикл потока записи: берём задания и возвращаем ответы.
fn worker_loop(
    // Исполнитель записи: настоящая атомарная запись или подставной в тестах.
    writer: &dyn ProjectWriter,
    // Очередь заданий: она закрывается вместе с приложением.
    jobs: &Receiver<Saving>,
    // Очередь ответов для приложения.
    outcomes: &std::sync::mpsc::Sender<WriteOutcome>,
) {
    // Работаем, пока приходят задания.
    while let Ok(saving) = jobs.recv() {
        let stored = saving.store(writer);
        // Ответ отправляется в приложение; если оно закрылось, поток заканчивается.
        if outcomes.send(WriteOutcome { saving, stored }).is_err() {
            break;
        }
    }
}
