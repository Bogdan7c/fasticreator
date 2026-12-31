//! Очередь, менеджер моделей и память сети между кусками на настоящем Vulkan.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use gpu::{Gpu, GpuError, Purpose, Validation};
use neural::{journal::JOB, *};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
        mpsc,
    },
    time::Duration,
};
use trace::{Level, Limits, Number, Phase, Record, Recorder};

const WAIT: Duration = Duration::from_secs(20);

fn open() -> (Gpu, Neural) {
    let gpu =
        Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки");
    let neural = Neural::start(gpu.clone(), || {}).unwrap();
    (gpu, neural)
}

fn assert_clean(gpu: &Gpu) {
    gpu.wait_idle(WAIT).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// Задание из пустых кусков, которое отмечает каждый кусок в общем журнале.
struct Logged {
    name: char,
    left: u32,
    log: Arc<Mutex<String>>,
    /// Первый кусок ждёт разрешения: так тест успевает поставить в очередь остальных.
    gate: Option<mpsc::Receiver<()>>,
    started: Option<mpsc::Sender<()>>,
}

impl Logged {
    fn new(name: char, left: u32, log: &Arc<Mutex<String>>) -> Self {
        Self {
            name,
            left,
            log: log.clone(),
            gate: None,
            started: None,
        }
    }

    /// То же, но первый кусок сообщает о начале и ждёт отмашки.
    fn gated(mut self) -> (Self, mpsc::Receiver<()>, mpsc::Sender<()>) {
        let (open, gate) = mpsc::channel();
        let (started, has_started) = mpsc::channel();
        self.gate = Some(gate);
        self.started = Some(started);
        (self, has_started, open)
    }
}

impl Job for Logged {
    type Output = char;

    fn step(&mut self, desk: &Desk) -> Result<Step<char>> {
        if let Some(started) = self.started.take() {
            started.send(()).unwrap();
        }
        if let Some(gate) = self.gate.take() {
            gate.recv_timeout(WAIT).unwrap();
        }
        if self.left == 0 {
            return Ok(Step::Done(self.name));
        }
        self.left -= 1;
        self.log.lock().unwrap().push(self.name);
        Ok(Step::Working {
            submission: desk.gpu().computation()?.submit()?,
            progress: 0.5,
        })
    }
}

/// Срочное вклинивается в начатое долгое, равные идут по очереди.
#[test]
fn urgent_job_interrupts_the_background_one() {
    let (gpu, neural) = open();
    let log = Arc::default();
    let (slow, started, open_gate) = Logged::new('b', 4, &log).gated();
    let slow = neural.run(Urgency::Background, slow);
    started.recv_timeout(WAIT).unwrap();
    let next = neural.run(Urgency::Background, Logged::new('c', 2, &log));
    let urgent = neural.run(Urgency::Interactive, Logged::new('i', 3, &log));
    open_gate.send(()).unwrap();
    assert_eq!(slow.wait(WAIT).unwrap(), Ok('b'));
    assert_eq!(next.wait(WAIT).unwrap(), Ok('c'));
    assert_eq!(urgent.wait(WAIT).unwrap(), Ok('i'));
    assert_eq!(*log.lock().unwrap(), "biiibbbcc");
    assert_eq!(slow.progress(), 0.5);
    assert_clean(&gpu);
}

/// Брошенная квитанция останавливает и начатое задание, и то, что ещё в очереди.
#[test]
fn stale_job_is_dropped() {
    let (_gpu, neural) = open();
    let log = Arc::default();
    let (stale, started, open_gate) = Logged::new('s', u32::MAX, &log).gated();
    let stale = neural.run(Urgency::Interactive, stale);
    started.recv_timeout(WAIT).unwrap();
    let queued = neural.run(Urgency::Interactive, Logged::new('q', 5, &log));
    drop((stale, queued));
    let fresh = neural.run(Urgency::Interactive, Logged::new('f', 1, &log));
    open_gate.send(()).unwrap();
    assert_eq!(fresh.wait(WAIT).unwrap(), Ok('f'));
    assert_eq!(*log.lock().unwrap(), "sf");
}

/// Очередь занята чужим, и ждать ответа приходится долго. Всё это время ждущего спрашивают, нужен ли ответ: иначе ни остановить его, ни отличить от зависшего.
#[test]
fn a_waiting_customer_is_asked_whether_the_answer_is_wanted() {
    let (_gpu, neural) = open();
    let log = Arc::default();
    let (alien, started, open_gate) = Logged::new('a', 1, &log).gated();
    let alien = neural.run(Urgency::Interactive, alien);
    started.recv_timeout(WAIT).unwrap();
    let own = neural.run(Urgency::Interactive, Logged::new('o', 1, &log));
    let questions = AtomicU32::new(0);
    let twice = || questions.fetch_add(1, Ordering::Relaxed) < 2;
    let waited = own.wait_while_wanted(WAIT, &twice);
    assert!(matches!(waited, Waited::NotWanted));
    assert_eq!(questions.load(Ordering::Relaxed), 3);
    let nothing = Duration::ZERO;
    assert!(matches!(
        own.wait_while_wanted(nothing, &|| true),
        Waited::Late
    ));
    // Пока ответ отложен, вопрос не возвращается. Видеокарта в этом не виновата, и срок ждёт вместе с ним.
    let patience = Duration::from_millis(300);
    let held = || {
        if questions.fetch_add(1, Ordering::Relaxed) == 3 {
            std::thread::sleep(patience * 2);
            open_gate.send(()).unwrap();
        }
        true
    };
    let waited = own.wait_while_wanted(patience, &held);
    assert!(matches!(waited, Waited::Answered(Ok('o'))));
    assert_eq!(alien.wait(WAIT).unwrap(), Ok('a'));
}

struct Broken(NeuralError);

impl Job for Broken {
    type Output = ();

    fn step(&mut self, _desk: &Desk) -> Result<Step<()>> {
        Err(self.0.clone())
    }
}

struct Panicking;

impl Job for Panicking {
    type Output = ();

    fn step(&mut self, _desk: &Desk) -> Result<Step<()>> {
        panic!("проверка паники")
    }
}

/// Ошибка доходит до заказчика, а паника одного задания не отнимает нейросети у других.
#[test]
fn failures_reach_the_customer_and_stay_there() {
    let (_gpu, neural) = open();
    let error = NeuralError::Gpu(GpuError::OutOfMemory("проверка".into()));
    let failed = neural.run(Urgency::Interactive, Broken(error.clone()));
    assert_eq!(failed.wait(WAIT).unwrap(), Err(error));
    let crashed = neural.run(Urgency::Interactive, Panicking);
    assert_eq!(crashed.wait(WAIT).unwrap(), Err(NeuralError::Stopped));
    let log = Arc::default();
    let alive = neural.run(Urgency::Interactive, Logged::new('a', 1, &log));
    assert_eq!(alive.wait(WAIT).unwrap(), Ok('a'));
}

/// Задание, которое, исчезая, заказывает следующее.
struct Successor(Option<(Neural, mpsc::Sender<Ticket<char>>, Logged)>);

impl Job for Successor {
    type Output = ();

    fn step(&mut self, _desk: &Desk) -> Result<Step<()>> {
        Ok(Step::Done(()))
    }
}

impl Drop for Successor {
    fn drop(&mut self) {
        if let Some((neural, tickets, next)) = self.0.take() {
            tickets.send(neural.run(Urgency::Background, next)).unwrap();
        }
    }
}

/// Отменённое задание вправе звать очередь из своего `Drop`: замок его не держит.
#[test]
fn cancelled_job_may_use_the_queue_while_it_is_dropped() {
    let (_gpu, neural) = open();
    let log = Arc::default();
    let (first, started, open_gate) = Logged::new('f', 1, &log).gated();
    let first = neural.run(Urgency::Interactive, first);
    started.recv_timeout(WAIT).unwrap();
    let (tickets, successors) = mpsc::channel();
    let heir = (neural.clone(), tickets, Logged::new('n', 1, &log));
    drop(neural.run(Urgency::Interactive, Successor(Some(heir))));
    open_gate.send(()).unwrap();
    assert_eq!(first.wait(WAIT).unwrap(), Ok('f'));
    let next = successors.recv_timeout(WAIT).unwrap();
    assert_eq!(next.wait(WAIT).unwrap(), Ok('n'));
}

/// Поток может упасть и не по вине задания. Никто после этого не ждёт вечно.
#[test]
fn death_of_the_thread_is_told_to_everyone() {
    let gpu =
        Gpu::headless(Validation::Strict).expect("для проверки нужны Vulkan 1.3 и слой проверки");
    let neural = Neural::start(gpu, || panic!("проверка паники")).unwrap();
    let log = Arc::default();
    let long = neural.run(Urgency::Background, Logged::new('l', u32::MAX, &log));
    assert_eq!(long.wait(WAIT).unwrap(), Err(NeuralError::Stopped));
    let late = neural.run(Urgency::Background, Logged::new('x', 1, &log));
    assert_eq!(late.wait(WAIT).unwrap(), Err(NeuralError::Stopped));
}

/// При закрытии редактора недоделанные задания получают отказ, а не вечное ожидание.
#[test]
fn closing_answers_everyone() {
    let (_gpu, neural) = open();
    let log = Arc::default();
    let (endless, started, open_gate) = Logged::new('e', u32::MAX, &log).gated();
    let endless = neural.run(Urgency::Background, endless);
    started.recv_timeout(WAIT).unwrap();
    let queued = neural.run(Urgency::Background, Logged::new('q', 1, &log));
    open_gate.send(()).unwrap();
    drop(neural);
    assert_eq!(endless.poll(), Some(Err(NeuralError::Stopped)));
    assert_eq!(queued.poll(), Some(Err(NeuralError::Stopped)));
}

static LOADS: AtomicU32 = AtomicU32::new(0);

/// Модель без сети: только занимает память.
struct Heavy(gpu::Buffer);

impl Model for Heavy {
    type Key = ();

    fn load(gpu: &Gpu, (): &()) -> Result<Self> {
        LOADS.fetch_add(1, Ordering::Relaxed);
        Ok(Self(gpu.create_storage(Purpose::Model, 1 << 20)?))
    }

    fn bytes(&self) -> u64 {
        self.0.size()
    }
}

/// Берёт модель, держит её, пока не разрешат отпустить, и просит у видеокарты невозможного.
struct UsesModel;

impl Job for UsesModel {
    type Output = u64;

    fn step(&mut self, desk: &Desk) -> Result<Step<u64>> {
        let model = desk.model::<Heavy>(&())?;
        // Модель в работе: даже при нехватке памяти её не трогают.
        let _ = desk.gpu().make_room(1 << 50);
        assert!(Arc::strong_count(&model) > 1);
        Ok(Step::Done(desk.gpu().memory().used(Purpose::Model)))
    }
}

/// Модель загружается один раз, лежит готовой, а при нехватке памяти уходит и возвращается.
#[test]
fn model_is_shared_kept_and_evicted_under_pressure() {
    let (gpu, neural) = open();
    if gpu.memory().allowance.is_none() {
        return;
    }
    let ask = || {
        neural
            .run(Urgency::Interactive, UsesModel)
            .wait(WAIT)
            .unwrap()
            .unwrap()
    };
    assert_eq!((ask(), ask()), (1 << 20, 1 << 20));
    assert_eq!(LOADS.load(Ordering::Relaxed), 1);
    assert_eq!(gpu.memory().used(Purpose::Model), 1 << 20);
    // Просит кадр или декодер, а не нейросеть: запас общий.
    assert!(gpu.make_room(1 << 50).is_err());
    assert_eq!(gpu.memory().used(Purpose::Model), 0);
    assert_eq!(ask(), 1 << 20);
    assert_eq!(LOADS.load(Ordering::Relaxed), 2);
}

/// Сеть из одной операции: копит сумму ряд за рядом и помнит два прошлых ряда.
fn counter(gpu: &Gpu) -> (Arc<Network>, TensorId, TensorId) {
    const BODY: &str = "
@compute @workgroup_size(1) fn main() {
    var sum = total[0];
    for (var row = 0u; row < STEPS; row++) {
        sum += source[source_start + row];
        result[result_start + row] = sum + 100.0 * source[source_start + row - 2u];
    }
    total[0] = sum;
}";
    let mut network = NetworkBuilder::new("счётчик", 4);
    let source = network.tensor(Shape::flat(1));
    network.remember(source, 2);
    let total = network.state(Beginning::Numbers(vec![1000.0]));
    let result = network.tensor(Shape::flat(1));
    network.operation(Operation {
        label: "сумма".into(),
        body: BODY,
        constants: vec![],
        helpers: String::new(),
        bindings: vec![
            Binding::reads("source", Element::Float, source),
            Binding::state("total", Element::Float, total),
            Binding::writes("result", result),
        ],
        groups: 1,
    });
    (Arc::new(network.finish(gpu).unwrap()), source, result)
}

fn run(
    gpu: &Gpu,
    session: &mut Session,
    from: TensorId,
    to: TensorId,
    input: [f32; 4],
) -> Vec<f32> {
    let mut computation = gpu.computation().unwrap();
    session
        .run(&mut computation, &[(from, Input::Numbers(&input))])
        .unwrap();
    let result = computation
        .download(session.rows(to), session.row_bytes(to))
        .unwrap();
    let submission = computation.submit().unwrap();
    let bytes = result.read(gpu, submission, WAIT).unwrap();
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|number| f32::from_le_bytes(*number))
        .collect()
}

/// Состояние переходит из куска в кусок, у каждого прогона своё, и его можно забыть.
#[test]
fn memory_carries_over_between_pieces_and_not_between_sessions() {
    let (gpu, _neural) = open();
    let (network, from, to) = counter(&gpu);
    let mut first = Session::new(&gpu, network.clone()).unwrap();
    let mut second = Session::new(&gpu, network).unwrap();
    let step = |session: &mut Session, input| run(&gpu, session, from, to, input);
    let beginning = [1001.0, 1003.0, 1106.0, 1210.0];
    assert_eq!(step(&mut first, [1.0, 2.0, 3.0, 4.0]), beginning);
    // Другой прогон начинает с нуля, хотя сеть та же.
    assert_eq!(step(&mut second, [1.0, 2.0, 3.0, 4.0]), beginning);
    // Два первых ряда видят хвост прошлого куска: 3 и 4.
    assert_eq!(
        step(&mut first, [1.0, 1.0, 1.0, 1.0]),
        [1311.0, 1412.0, 1113.0, 1114.0]
    );
    first.restart();
    assert_eq!(step(&mut first, [1.0, 2.0, 3.0, 4.0]), beginning);
    assert_clean(&gpu);
}

/// Ответ одной сети становится входом другой, не покидая видеопамяти.
#[test]
fn networks_exchange_buffers_directly() {
    let (gpu, _neural) = open();
    let (network, from, to) = counter(&gpu);
    let mut first = Session::new(&gpu, network.clone()).unwrap();
    let mut second = Session::new(&gpu, network).unwrap();
    let mut computation = gpu.computation().unwrap();
    first
        .run(&mut computation, &[(from, Input::Numbers(&[0.0; 4]))])
        .unwrap();
    second
        .run(&mut computation, &[(from, Input::Buffer(first.rows(to)))])
        .unwrap();
    let result = computation
        .download(second.rows(to), second.row_bytes(to))
        .unwrap();
    let submission = computation.submit().unwrap();
    let bytes = result.read(&gpu, submission, WAIT).unwrap();
    // Первая отдаёт четыре тысячи, вторая копит их к своей и добавляет ряд двухшаговой давности.
    let last = f32::from_le_bytes(*bytes.last_chunk().unwrap());
    assert_eq!(last, 5000.0 + 100_000.0);
    assert_clean(&gpu);
}

#[test]
fn mistakes_in_a_network_are_explained() {
    let (gpu, _neural) = open();
    let (network, from, _) = counter(&gpu);
    let mut session = Session::new(&gpu, network).unwrap();
    let mut computation = gpu.computation().unwrap();
    let short = session.run(&mut computation, &[(from, Input::Numbers(&[1.0]))]);
    assert!(matches!(short, Err(NeuralError::Network { .. })));

    let mut builder = NetworkBuilder::new("короткая", 4);
    let tensor = builder.tensor(Shape::flat(1));
    assert!(builder.reshape(tensor, Shape::flat(2)).is_err());
    // Прошлого нужно больше, чем рядов в прогоне: хвост было бы неоткуда взять.
    builder.remember(tensor, 5);
    assert!(builder.finish(&gpu).is_err());

    assert!(matches!(
        Weights::read(b"not weights"),
        Err(NeuralError::Weights(_))
    ));
}

/// Сколько задание ждало, сколько кусков в нём было и чем кончилось, видно по одной записи.
#[test]
fn a_job_tells_how_long_it_waited_and_how_it_ended() {
    // Столько кусков нет ни у одного задания соседних проверок: журнал у процесса один.
    const PIECES: u32 = 37;
    const HELD: Duration = Duration::from_millis(60);
    let limits = Limits {
        memory_bytes: 16 << 20,
        records_per_thread: NonZeroUsize::new(1 << 10).unwrap(),
    };
    let journal = Recorder::new(limits).unwrap();
    journal.set_every_level(Level::Telemetry);
    trace::install(journal.clone()).unwrap();
    let (_gpu, neural) = open();
    let log = Arc::default();
    let (first, started, open_gate) = Logged::new('a', 1, &log).gated();
    let first = neural.run(Urgency::Interactive, first);
    started.recv_timeout(WAIT).unwrap();
    let queued = neural.run(Urgency::Background, Logged::new('b', PIECES, &log));
    std::thread::sleep(HELD);
    open_gate.send(()).unwrap();
    first.wait(WAIT).unwrap().unwrap();
    queued.wait(WAIT).unwrap().unwrap();
    // Последний шаг кусков не отправляет, а только отдаёт ответ.
    let steps = i64::from(PIECES) + 1;
    let records = journal.last(WAIT);
    let whole = |record: &Record, name: &str| match record.value(name).map(|value| value.number) {
        Some(Number::Whole(number)) => number,
        other => panic!("{name}: {other:?}"),
    };
    let mut told = records.records().filter(|record| {
        record.is(&JOB) && record.phase == Phase::Begin && whole(record, "pieces") == steps
    });
    let told = told.next().expect("о задании ни слова");
    assert_eq!((whole(&told, "urgency"), whole(&told, "result")), (2, 1));
    assert!(whole(&told, "waited") >= HELD.as_nanos() as i64);
}
