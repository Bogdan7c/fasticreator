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
use crate::editor::{CountBegin, SaveTicket};
// Импортируем документ: в поток уходит его снимок.
use crate::model::identity::ProjectIdentity;
use crate::model::project::Project;
use crate::model::window_view::WindowView;
// Импортируем исполнителя записи и причину отказа записи.
use crate::project_file::{
    CounterError, ProjectRecord, ProjectWriter, WriteError, raise_counter, save_document,
};

/// Сколько заданий помещается в очереди. Двух сохранений сразу приложение не запускает, но пока дописывается счёт номеров,
/// человек вправе сохранить и сам.
const JOB_QUEUE_CAPACITY: usize = 2;

/// Что сделать с файлом проекта.
pub enum FileJob {
    Write(WriteJob),
    /// Дописать в файл проекта счёт номеров, если файл всё ещё тот.
    Count(PathBuf, CountBegin),
}

/// Что записали.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    Project,
    /// Один счёт номеров: человек об этой записи не просил.
    Counter,
}

/// Почему записать не удалось.
pub enum WriteRefusal {
    Project(WriteError),
    Counter(CounterError),
}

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
        what: Written,
    },
    // Запись не удалась: прежний файл проекта остался целым.
    Failed {
        // Метка записи, к которой относится ответ.
        ticket: SaveTicket,
        // Путь, по которому пытались записать файл.
        path: PathBuf,
        // Причина отказа.
        reason: WriteRefusal,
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
    jobs: Option<SyncSender<FileJob>>,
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
        let (jobs, incoming) = sync_channel::<FileJob>(JOB_QUEUE_CAPACITY);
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
    pub fn submit(&self, job: FileJob) -> Result<(), SubmitError> {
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
    jobs: &Receiver<FileJob>,
    // Очередь ответов для приложения.
    outcomes: &std::sync::mpsc::Sender<WriteOutcome>,
) {
    // Работаем, пока приходят задания.
    while let Ok(job) = jobs.recv() {
        let outcome = match job {
            FileJob::Write(job) => write_project(job, writer),
            FileJob::Count(path, begin) => write_counter(path, &begin, writer),
        };
        // Ответ отправляется в приложение; если оно закрылось, поток заканчивается.
        if outcomes.send(outcome).is_err() {
            break;
        }
    }
}

/// Пишет файл проекта по снимку документа.
fn write_project(job: WriteJob, writer: &dyn ProjectWriter) -> WriteOutcome {
    let WriteJob {
        ticket,
        path,
        document,
        identity,
        view,
    } = job;
    let record = ProjectRecord::of_project(&document, identity).seen_as(view);
    match save_document(record, &path, writer) {
        // Успешная запись сообщает путь и время.
        Ok(saved) => WriteOutcome::Written {
            ticket,
            path: saved.path,
            written_at: saved.written_at,
            what: Written::Project,
        },
        // Отказ записи не портит прежний файл проекта.
        Err(error) => WriteOutcome::Failed {
            ticket,
            path,
            reason: WriteRefusal::Project(error),
        },
    }
}

fn write_counter(path: PathBuf, begin: &CountBegin, writer: &dyn ProjectWriter) -> WriteOutcome {
    let ticket = begin.ticket;
    match raise_counter(&path, (&begin.in_file, begin.reached), writer) {
        Ok(written_at) => WriteOutcome::Written {
            ticket,
            path,
            written_at,
            what: Written::Counter,
        },
        Err(reason) => WriteOutcome::Failed {
            ticket,
            path,
            reason: WriteRefusal::Counter(reason),
        },
    }
}
