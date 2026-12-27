//! Фоновая запись файла проекта.
//!
//! Файл пишется в отдельном потоке: большой проект не должен морозить окно, а состояние
//! «идёт запись» обязано быть настоящим, а не мгновенным. Поток один и живёт вместе с приложением:
//! задания приходят по очереди, ответы (успех или отказ) возвращаются метками записи, чтобы
//! запоздалый ответ не отметил сохранённым более свежий документ.
//!
//! Что попадает в поток: путь и снимок документа. Что не попадает: сам владелец документа —
//! он остаётся в потоке интерфейса, и запись его не касается.

// Импортируем путь файла проекта.
use std::path::PathBuf;
// Импортируем разделяемое владение снимком: он же становится эталоном сохранности.
use std::sync::Arc;
// Импортируем каналы: очередь заданий и очередь ответов.
use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, channel, sync_channel};
// Импортируем поток: запись идёт вне кадра интерфейса.
use std::thread::JoinHandle;
// Импортируем системное время: время успешной записи приходит от исполнителя.
use std::time::SystemTime;

// Импортируем метку записи: по ней ответ связывается с запросом.
use crate::editor::SaveTicket;
// Импортируем документ: в поток уходит его снимок.
use crate::model::identity::ProjectIdentity;
use crate::model::project::Project;
use crate::model::window_view::WindowView;
// Импортируем исполнителя записи и причину отказа записи.
use crate::project_file::{ProjectRecord, ProjectWriter, WriteError, save_document};

// Сколько заданий помещается в очереди.
// Одной записи достаточно: вторую того же документа приложение не запускает.
const JOB_QUEUE_CAPACITY: usize = 1;

// Задание на запись файла проекта.
pub struct WriteJob {
    // Метка записи: ответ вернётся с ней же.
    pub ticket: SaveTicket,
    // Путь, по которому кладётся файл проекта.
    pub path: PathBuf,
    // Снимок документа: его записывает исполнитель.
    pub document: Arc<Project>,
    /// Личность, с которой проект ляжет в файл.
    pub identity: Option<ProjectIdentity>,
    /// Как на проект смотрят: в документ это не входит.
    pub view: WindowView,
}

// Ответ фоновой записи.
pub enum WriteOutcome {
    // Файл записан: время успешной записи пришло от исполнителя.
    Written {
        // Метка записи, к которой относится ответ.
        ticket: SaveTicket,
        // Путь, по которому лежит файл проекта.
        path: PathBuf,
        // Время успешной записи.
        written_at: SystemTime,
    },
    // Запись не удалась: прежний файл проекта остался целым.
    Failed {
        // Метка записи, к которой относится ответ.
        ticket: SaveTicket,
        // Путь, по которому пытались записать файл.
        path: PathBuf,
        // Причина отказа.
        error: WriteError,
    },
}

// Почему задание не удалось отдать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    // Очередь занята: предыдущая запись ещё не забрана приложением.
    Busy,
    // Рабочий поток уже закрыт.
    Closed,
}

// Фоновая запись файла проекта: поток, очередь заданий и очередь ответов.
pub struct SaveWorker {
    // Очередь заданий: `None` означает, что поток уже закрывается.
    jobs: Option<SyncSender<WriteJob>>,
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
        let (jobs, incoming) = sync_channel::<WriteJob>(JOB_QUEUE_CAPACITY);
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
    pub fn submit(&self, job: WriteJob) -> Result<(), SubmitError> {
        // Работаем только с живой очередью.
        let Some(jobs) = self.jobs.as_ref() else {
            // Приложение уже закрывает запись.
            return Err(SubmitError::Closed);
        };
        // Пробуем положить задание, не дожидаясь освобождения очереди.
        jobs.try_send(job).map_err(|error| match error {
            // Очередь занята: предыдущая запись ещё не завершена.
            std::sync::mpsc::TrySendError::Full(_) => SubmitError::Busy,
            // Поток закрыт: записывать больше некому.
            std::sync::mpsc::TrySendError::Disconnected(_) => SubmitError::Closed,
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
    jobs: &Receiver<WriteJob>,
    // Очередь ответов для приложения.
    outcomes: &std::sync::mpsc::Sender<WriteOutcome>,
) {
    // Работаем, пока приходят задания.
    while let Ok(job) = jobs.recv() {
        // Пишем файл проекта по снимку документа.
        let record = ProjectRecord::of_project(&job.document, job.identity).seen_as(job.view);
        let outcome = match save_document(record, &job.path, writer) {
            // Успешная запись сообщает путь, время и размер.
            Ok(saved) => WriteOutcome::Written {
                // Метка записи возвращается приложению.
                ticket: job.ticket,
                // Путь, по которому лежит файл проекта.
                path: saved.path,
                // Время успешной записи.
                written_at: saved.written_at,
            },
            // Отказ записи не портит прежний файл проекта.
            Err(error) => WriteOutcome::Failed {
                // Метка записи возвращается приложению.
                ticket: job.ticket,
                // Путь, по которому пытались записать файл.
                path: job.path,
                // Причина отказа.
                error,
            },
        };
        // Ответ отправляется в приложение; если оно закрылось, поток заканчивается.
        if outcomes.send(outcome).is_err() {
            break;
        }
    }
}
