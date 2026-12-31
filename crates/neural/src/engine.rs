//! Очередь заданий. Один поток готовит работу для видеокарты короткими кусками. Перед каждым
//! куском он заново решает, что важнее: срочное задание вклинивается в долгое, а задание,
//! ответ которого больше никому не нужен, бросается.
use crate::{
    error::{NeuralError, Result},
    journal::{Ended, Story},
    shelf::{Model, Shelf},
};
use gpu::{Gpu, Submission};
use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// Сколько кусков лежит у видеокарты сразу. Один считается, второй ждёт готовым: видеокарта
/// не простаивает, а срочное задание пропускает вперёд себя не больше двух кусков.
const PIECES_AHEAD: usize = 2;
/// Дольше исправная видеокарта один кусок не считает.
const PIECE_PATIENCE: Duration = Duration::from_secs(20);
/// Сколько модель лежит в видеопамяти без дела.
const MODEL_REST: Duration = Duration::from_secs(60);
/// Как часто тот, кто ждёт ответа, спрашивает, нужен ли он ещё. Не настройка: отмену человек слышит сразу, а вопрос ничего не стоит.
const GLANCE: Duration = Duration::from_millis(50);

/// Кто ждёт ответа. Порядок вариантов — порядок исполнения.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Urgency {
    /// Человек смотрит на экран и ждёт.
    Interactive,
    /// Анализ впрок: подождёт.
    Background,
}

/// Чем закончился кусок.
pub enum Step<T> {
    /// Кусок отправлен. `progress` — какая доля задания готова, от нуля до единицы.
    Working {
        submission: Submission,
        progress: f32,
    },
    Done(T),
}

/// Задание. Между вызовами `step` хранит своё состояние само, поэтому его можно отложить и
/// продолжить с того же места.
pub trait Job: Send + 'static {
    type Output: Send + 'static;

    /// Отправляет следующий кусок работы. Кусок должен быть коротким, десятки миллисекунд:
    /// переключиться посреди него нельзя.
    fn step(&mut self, desk: &Desk) -> Result<Step<Self::Output>>;
}

/// Всё, что нужно заданию для работы.
pub struct Desk {
    gpu: Gpu,
    shelf: Arc<Shelf>,
}

impl Desk {
    pub fn gpu(&self) -> &Gpu {
        &self.gpu
    }

    /// Модель; загружается при первом обращении. Пока ссылка жива, модель не вытеснят.
    /// `key` выбирает одну из моделей этого вида.
    pub fn model<M: Model>(&self, key: &M::Key) -> Result<Arc<M>> {
        self.shelf.take(&self.gpu, key)
    }
}

/// Ответ задания.
pub type Outcome<T> = Result<T>;

/// Общая память задания и того, кто его заказал.
struct Order<T> {
    outcome: Mutex<Option<Outcome<T>>>,
    ready: Condvar,
    is_cancelled: AtomicBool,
    /// Доля готового в битах `f32`.
    progress: AtomicU32,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Под замками только готовые значения: паника соседа их не портит.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Чем кончилось ожидание ответа, который мог стать не нужен.
pub enum Waited<T> {
    Answered(Outcome<T>),
    /// Ответ больше никому не нужен.
    NotWanted,
    /// За отведённое время не успели.
    Late,
}

/// Квитанция на задание. Если её бросить, задание отменяется: так устаревший расчёт сам
/// исчезает, когда вместо него заказали новый.
#[must_use = "без квитанции задание сразу отменится"]
pub struct Ticket<T>(Arc<Order<T>>);

impl<T> Ticket<T> {
    /// Забирает ответ, если он готов. Второй раз ответа не будет.
    pub fn poll(&self) -> Option<Outcome<T>> {
        lock(&self.0.outcome).take()
    }

    /// Ждёт ответа. `None`: за отведённое время не успели.
    pub fn wait(&self, timeout: Duration) -> Option<Outcome<T>> {
        let outcome = lock(&self.0.outcome);
        let (mut outcome, _) = self
            .0
            .ready
            .wait_timeout_while(outcome, timeout, |outcome| outcome.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        outcome.take()
    }

    /// Ждёт ответа, пока он нужен. `is_wanted` спрашивают много раз в секунду, даже пока задание стоит за чужим: по этим вопросам и видно, что
    /// ждущий не завис. Вопрос вправе и задержать, пока работа отложена: в срок это время не идёт.
    pub fn wait_while_wanted(&self, patience: Duration, is_wanted: &dyn Fn() -> bool) -> Waited<T> {
        let mut deadline = Instant::now() + patience;
        loop {
            if let Some(outcome) = self.wait(GLANCE) {
                return Waited::Answered(outcome);
            }
            let asked = Instant::now();
            if !is_wanted() {
                return Waited::NotWanted;
            }
            deadline += asked.elapsed();
            if Instant::now() > deadline {
                return Waited::Late;
            }
        }
    }

    /// Какая доля готова, от нуля до единицы.
    pub fn progress(&self) -> f32 {
        f32::from_bits(self.0.progress.load(Ordering::Relaxed))
    }
}

impl<T> Drop for Ticket<T> {
    fn drop(&mut self) {
        self.0.is_cancelled.store(true, Ordering::Relaxed);
    }
}

/// Задание, про ответ которого очередь ничего не знает.
trait Runnable: Send {
    fn is_cancelled(&self) -> bool;
    /// Делает кусок. `None`: задание закончено, ответ отдан.
    fn advance(&mut self, desk: &Desk) -> Option<Submission>;
}

struct Running<J: Job> {
    job: J,
    order: Arc<Order<J::Output>>,
    is_answered: bool,
    story: Story,
}

impl<J: Job> Running<J> {
    fn answer(&mut self, outcome: Outcome<J::Output>) {
        self.is_answered = true;
        *lock(&self.order.outcome) = Some(outcome);
        self.order.ready.notify_all();
    }
}

impl<J: Job> Runnable for Running<J> {
    fn is_cancelled(&self) -> bool {
        self.order.is_cancelled.load(Ordering::Relaxed)
    }

    fn advance(&mut self, desk: &Desk) -> Option<Submission> {
        self.story.takes_a_piece();
        match self.job.step(desk) {
            Ok(Step::Working {
                submission,
                progress,
            }) => {
                self.order
                    .progress
                    .store(progress.to_bits(), Ordering::Relaxed);
                Some(submission)
            }
            Ok(Step::Done(output)) => {
                self.story.ends(Ended::Done);
                self.answer(Ok(output));
                None
            }
            Err(error) => {
                self.story.ends(Ended::Failed);
                self.answer(Err(error));
                None
            }
        }
    }
}

impl<J: Job> Drop for Running<J> {
    fn drop(&mut self) {
        // Задание ушло без ответа: очередь закрылась или оно упало. Ждущий не должен ждать
        // вечно. Забранный раньше ответ это не портит: заказчик своё уже получил.
        if !self.is_answered {
            self.answer(Err(NeuralError::Stopped));
        }
    }
}

struct Waiting {
    urgency: Urgency,
    /// Порядок поступления: равные по срочности идут по очереди.
    number: u64,
    job: Box<dyn Runnable>,
}

#[derive(Default)]
struct Line {
    waiting: Vec<Waiting>,
    accepted: u64,
    is_closed: bool,
}

#[derive(Default)]
struct Queue {
    line: Mutex<Line>,
    changed: Condvar,
}

/// Нейросети. Копия дешёвая: поток, видеокарта и модели одни на всех.
#[derive(Clone)]
pub struct Neural(Arc<Inner>);

struct Inner {
    queue: Arc<Queue>,
    worker: Option<JoinHandle<()>>,
}

impl Neural {
    /// `on_change` зовётся с потока нейросетей после каждого куска: окну пора перерисоваться.
    pub fn start(gpu: Gpu, on_change: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let queue = Arc::new(Queue::default());
        let shelf = Arc::new(Shelf::default());
        let evictable: Arc<dyn gpu::Evictable> = shelf.clone();
        gpu.add_evictable(Arc::downgrade(&evictable));
        let desk = Desk { gpu, shelf };
        let worker_queue = queue.clone();
        let worker = std::thread::Builder::new()
            .name("neural".into())
            .spawn(move || work(&worker_queue, &desk, &on_change))?;
        Ok(Self(Arc::new(Inner {
            queue,
            worker: Some(worker),
        })))
    }

    /// Ставит задание в очередь. Ответ придёт в квитанцию.
    pub fn run<J: Job>(&self, urgency: Urgency, job: J) -> Ticket<J::Output> {
        let order = Arc::new(Order {
            outcome: Mutex::new(None),
            ready: Condvar::new(),
            is_cancelled: AtomicBool::new(false),
            progress: AtomicU32::new(0),
        });
        let running = Box::new(Running {
            job,
            order: order.clone(),
            is_answered: false,
            story: Story::new(urgency),
        });
        let mut line = lock(&self.0.queue.line);
        if !line.is_closed {
            line.accepted += 1;
            let number = line.accepted;
            line.waiting.push(Waiting {
                urgency,
                number,
                job: running,
            });
            self.0.queue.changed.notify_all();
        }
        // Закрытой очереди задание не нужно: оно уничтожится и само ответит отказом.
        Ticket(order)
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        lock(&self.queue.line).is_closed = true;
        self.queue.changed.notify_all();
        // Поток мог держать последнюю копию сам: ждать самого себя нельзя.
        let worker = self
            .worker
            .take()
            .filter(|worker| worker.thread().id() != std::thread::current().id());
        if worker.is_some_and(|worker| worker.join().is_err()) {
            eprintln!("Поток нейросетей закончился паникой");
        }
    }
}

/// Закрывает очередь, чем бы поток ни кончился. Без этого после его смерти заказчики ждали бы
/// вечно, а новые задания копились бы нетронутыми.
struct Closing<'a>(&'a Queue);

impl Drop for Closing<'_> {
    fn drop(&mut self) {
        let mut line = lock(&self.0.line);
        line.is_closed = true;
        let abandoned = std::mem::take(&mut line.waiting);
        // Уничтожаясь, задания отвечают заказчикам и зовут чужой код: замок им не помеха.
        drop(line);
        drop(abandoned);
    }
}

fn work(queue: &Queue, desk: &Desk, on_change: &dyn Fn()) {
    let _closing = Closing(queue);
    let mut ahead: VecDeque<Submission> = VecDeque::new();
    while let Some(mut waiting) = next(queue, desk) {
        // Ошибка ожидания достанется самому заданию: оно ждёт те же куски.
        while ahead.len() >= PIECES_AHEAD {
            if let Some(oldest) = ahead.pop_front() {
                let _ = desk.gpu.wait(oldest, PIECE_PATIENCE);
            }
        }
        // Паника одного задания не должна отнимать нейросети у всех остальных.
        let advanced = catch_unwind(AssertUnwindSafe(|| waiting.job.advance(desk)));
        if let Ok(Some(submission)) = advanced {
            ahead.push_back(submission);
            lock(&queue.line).waiting.push(waiting);
        } else {
            drop(waiting);
        }
        on_change();
    }
}

/// Самое важное задание. Ждёт, если заданий нет; `None` — очередь закрыта.
fn next(queue: &Queue, desk: &Desk) -> Option<Waiting> {
    let mut line = lock(&queue.line);
    loop {
        if line.is_closed {
            return None;
        }
        let cancelled: Vec<_> = line
            .waiting
            .extract_if(.., |waiting| waiting.job.is_cancelled())
            .collect();
        if !cancelled.is_empty() {
            // Чужие задания уничтожаются без замка: в своём `Drop` они вправе звать очередь.
            drop(line);
            drop(cancelled);
            line = lock(&queue.line);
            continue;
        }
        let first = line
            .waiting
            .iter()
            .enumerate()
            .min_by_key(|(_, waiting)| (waiting.urgency, waiting.number))
            .map(|(index, _)| index);
        if let Some(index) = first {
            return Some(line.waiting.swap_remove(index));
        }
        let (woken, pause) = queue
            .changed
            .wait_timeout(line, MODEL_REST)
            .unwrap_or_else(PoisonError::into_inner);
        line = woken;
        if pause.timed_out() {
            // Вес модели уходит без замка очереди: новые задания ждать этого не должны.
            drop(line);
            desk.shelf.release_older_than(MODEL_REST);
            line = lock(&queue.line);
        }
    }
}
