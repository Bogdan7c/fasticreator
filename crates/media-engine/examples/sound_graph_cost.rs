//! Сколько стоит граф звука и успевает ли он к сроку: процессор против видеокарты, один голос и много, видеокарта
//! свободна и занята.
//!
//! Мерит тот же путь, которым звук идёт в плеере: дорожка с графом, микшер, блоки по расписанию. Звуковая карта не
//! нужна, в колонках тихо. Вторая таблица — то же для многих дорожек, у каждой свой граф. Запуск:
//! `cargo run --release -p media-engine --example sound_graph_cost [секунд на строку] [отсчётов в блоке графа]`.
//!
//! «Кадр» и «нейросеть» здесь изображает счёт на соседних полосах. Настоящую нагрузку — 4K-видео, физику, экспорт —
//! даёт сам редактор: его запускают рядом, а замер идёт в строках «ничем».
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
use gpu::{Buffer, ComputePipeline, ComputeSpec, Dispatch, Lane, Purpose, TimingFeed};
use media_engine::{
    Gpu, Validation,
    audio::{AudioMixer, GraphReport, GraphSettings, SoundWorkshop, TrackGraph, Urgency},
    time::{FrameRate, MediaTime},
    timeline::*,
};
use sound::{Course, Graph, Id, Link, NodeKey, Origin, Passage, Point, ProjectTime, Score};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

const RATE: u32 = 48_000;
/// Столько отсчётов поток звука просит за раз.
const REQUEST: u32 = 512;
const USUAL_SECONDS: u32 = 3;
const VOICES: [u32; 4] = [1, 32, 256, 1024];
const TRACKS: [usize; 4] = [1, 8, 32, 64];
const WAIT: Duration = Duration::from_secs(20);

/// Нагрузка: нитей столько, что ни один блок видеокарты не простаивает.
const TOIL: &str = "
@group(0) @binding(0) var<storage, read_write> numbers: array<u32>;
var<immediate> rounds: u32;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
    var number = numbers[id.x] + id.x;
    for (var round = 0u; round < rounds; round++) { number = number * 1664525u + 1013904223u; }
    numbers[id.x] = number;
}";
const TOILERS: u32 = 1 << 16;

/// Кто считает граф.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Engine {
    Processor,
    Card,
}

impl Engine {
    const fn told(self) -> &'static str {
        match self {
            Self::Processor => "процессор",
            Self::Card => "видеокарта",
        }
    }
}

/// Чем занята видеокарта.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Load {
    Nothing,
    PictureAndNetwork,
}

impl Load {
    const fn told(self) -> &'static str {
        match self {
            Self::Nothing => "ничем",
            Self::PictureAndNetwork => "кадром и нейросетью",
        }
    }

    /// Полоса, длина одной отправки и как часто они идут; `None` — подряд.
    fn toils(self) -> Vec<(Lane, Duration, Option<Duration>)> {
        match self {
            Self::Nothing => Vec::new(),
            Self::PictureAndNetwork => vec![
                (
                    Lane::Picture,
                    Duration::from_millis(12),
                    Some(Duration::from_micros(16_667)),
                ),
                (Lane::Background, Duration::from_millis(20), None),
            ],
        }
    }
}

struct Toiler<'a> {
    gpu: &'a Gpu,
    pipeline: ComputePipeline,
    rounds_per_millisecond: f64,
}

impl<'a> Toiler<'a> {
    fn new(gpu: &'a Gpu) -> Self {
        let spec = ComputeSpec {
            label: "нагрузка",
            wgsl: TOIL,
            entry: "main",
        };
        let mut toiler = Self {
            gpu,
            pipeline: gpu.create_compute_pipeline(&spec).unwrap(),
            rounds_per_millisecond: 1.0,
        };
        const ROUNDS: u32 = 2_000;
        let numbers = toiler.numbers();
        // Первая отправка разгоняет видеокарту, по второй судят о скорости.
        for _ in 0..2 {
            let began = Instant::now();
            let sent = toiler.send(Lane::Background, &numbers, ROUNDS);
            gpu.wait(sent, WAIT).unwrap();
            let spent = began.elapsed().as_secs_f64() * 1e3;
            toiler.rounds_per_millisecond = f64::from(ROUNDS) / spent;
        }
        toiler
    }

    fn numbers(&self) -> Buffer {
        let bytes = u64::from(TOILERS) * 4;
        self.gpu.create_storage(Purpose::Tensor, bytes).unwrap()
    }

    fn send(&self, lane: Lane, numbers: &Buffer, rounds: u32) -> gpu::Submission {
        let pass = Dispatch {
            pipeline: &self.pipeline,
            textures: &[],
            buffers: &[numbers],
            parameters: &rounds.to_ne_bytes(),
            groups: [TOILERS / 64, 1, 1],
        };
        if lane == Lane::Picture {
            let mut recorder = self.gpu.recorder().unwrap();
            recorder.dispatch(&pass).unwrap();
            return recorder.submit().unwrap();
        }
        let mut work = self.gpu.computation().unwrap();
        work.dispatch(&pass).unwrap();
        work.submit().unwrap()
    }

    /// Занимает полосу, пока не скажут хватит. Впереди всегда стоит ещё одна отправка: очередь не пустеет.
    fn keep_busy(&self, lane: Lane, work: Duration, every: Option<Duration>, enough: &AtomicBool) {
        let numbers = self.numbers();
        let rounds = (self.rounds_per_millisecond * work.as_secs_f64() * 1e3) as u32;
        let mut previous = None;
        while !enough.load(Ordering::Relaxed) {
            let began = Instant::now();
            let sent = self.send(lane, &numbers, rounds);
            if let Some(previous) = previous.replace(sent) {
                self.gpu.wait(previous, WAIT).unwrap();
            }
            if let Some(every) = every {
                thread::sleep(every.saturating_sub(began.elapsed()));
            }
        }
        if let Some(previous) = previous {
            self.gpu.wait(previous, WAIT).unwrap();
        }
    }
}

fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

/// Хор голосов с едущей высотой → усиление → эхо.
fn show(workshop: &SoundWorkshop, voices: u32) -> TrackGraph {
    let node = |key, name| {
        let node = sound::built_in_node(id(name)).unwrap();
        (NodeKey(key), node.clone())
    };
    let link = |from, to| Link {
        from: Origin::Node(NodeKey(from)),
        to: NodeKey(to),
        port: id("input"),
        passage: Passage::Instant,
    };
    let graph = Graph {
        nodes: vec![node(1, "sine"), node(2, "gain"), node(3, "delay")],
        links: vec![link(1, 2), link(2, 3)],
        exit: NodeKey(3),
    };
    let glide = (0..60).map(|second| Point {
        at: ProjectTime::from_ticks(second * sound::TICKS_PER_SECOND),
        value: if second % 2 == 0 { 110.0 } else { 440.0 },
        course: Course::Line,
    });
    let score = Score::default()
        .with_curve(NodeKey(1), id("frequency"), glide.collect())
        .with_knob(NodeKey(1), id("voices"), voices as f32)
        .with_knob(NodeKey(1), id("spread"), 0.7);
    TrackGraph::new(workshop.prepare(&graph).unwrap(), score).unwrap()
}

/// По дорожке на граф. Вместе они не громче одной.
fn montage(shows: &[TrackGraph]) -> Timeline {
    let tracks = shows.iter().enumerate().map(|(height, show)| AudioTrack {
        id: 1 + height as u64,
        height,
        gain: 0.2 / shows.len() as f32,
        balance: Balance::CENTER,
        effects: vec![AudioEffect::Graph(show.clone())].into(),
        automation: GainCurve::default(),
    });
    let canvas = PixelSize {
        width: 640,
        height: 360,
    };
    Timeline {
        canvas,
        material_frame: canvas,
        frame_rate: FrameRate {
            numerator: 60,
            denominator: 1,
        },
        audio: AudioFormat {
            sample_rate: RATE,
            channels: 2,
        },
        duration: MediaTime::from_secs_f64(60.0),
        after_end: AfterEnd::Empty,
        visual_tracks: Vec::new(),
        felt_tracks: Vec::new(),
        audio_tracks: tracks.collect(),
        master: MasterOutput::default(),
        audio_clips: Vec::new(),
        audio_layers: Vec::new(),
        reckoning: None,
    }
}

struct Measured {
    /// Сколько поток звука ждал каждый кусок, от быстрых к медленным.
    delays: Vec<Duration>,
    queue: Queue,
    reports: Vec<GraphReport>,
    /// Сколько видеокарта считала одну отправку.
    card: Option<Duration>,
}

impl Measured {
    /// Сколько ждали кусок в `share` случаях из ста, в миллисекундах.
    fn at(&self, share: usize) -> f64 {
        milliseconds(self.delays[(self.delays.len() - 1) * share / 100])
    }

    /// Сколько кусков готовили дольше, чем они звучат.
    fn slow(&self) -> usize {
        let slow = self.delays.iter();
        slow.filter(|delay| **delay > request_length()).count()
    }

    fn sum(&self, blocks: impl Fn(&GraphReport) -> u64) -> u64 {
        self.reports.iter().map(blocks).sum()
    }
}

/// Что видела очередь звука.
#[derive(Clone, Copy, Default)]
struct Queue {
    /// Сколько отправок ушло за всё время, вместе с пуском.
    sent: u64,
    /// Сколько их самое большее было в пути.
    most_in_flight: u64,
}

/// Просит звук кусками по расписанию проигрывателя. Возвращает, сколько ждали каждый кусок.
fn play(gpu: &Gpu, shows: &[TrackGraph], requests: u32) -> (Vec<Duration>, Queue) {
    let montage = montage(shows);
    let mut mixer = AudioMixer::new();
    mixer.set_urgency(Urgency::Live);
    let mut block = vec![0.0; REQUEST as usize * 2];
    let before = gpu.progress(Lane::Sound).unwrap().sent;
    let mut queue = Queue::default();
    // Первый кусок занимает память и прогревается: в плеере это время до пуска.
    assert_eq!(mixer.mix(&montage, montage.audio, 0, &mut block), vec![]);
    let began = Instant::now();
    let delays = (1..=requests)
        .map(|request| {
            let due = began + request_length() * request;
            thread::sleep(due.saturating_duration_since(Instant::now()));
            let asked = Instant::now();
            let start = i64::from(request) * i64::from(REQUEST);
            let issues = mixer.mix(&montage, montage.audio, start, &mut block);
            let delay = asked.elapsed();
            assert_eq!(issues, vec![]);
            let in_flight = gpu.progress(Lane::Sound).unwrap().in_flight();
            queue.most_in_flight = queue.most_in_flight.max(in_flight);
            delay
        })
        .collect();
    gpu.wait_idle(WAIT).unwrap();
    gpu.tidy_sound();
    queue.sent = gpu.progress(Lane::Sound).unwrap().sent - before;
    (delays, queue)
}

/// Сколько видеокарта считает обычную отправку. Отдельным прогоном: чтение отметок времени у некоторых драйверов ждёт
/// всю очередь и испортило бы замер сроков.
fn shader_time(gpu: &Gpu, shows: &[TrackGraph]) -> Option<Duration> {
    const REQUESTS: u32 = 20;
    let feed = gpu.watch_lanes(&[Lane::Sound], TimingFeed::USUAL_DEPTH);
    play(gpu, shows, REQUESTS);
    let timings = feed.take().timings;
    let mut own: Vec<Duration> = timings.iter().map(|timing| timing.busy()).collect();
    own.sort_unstable();
    own.get(own.len() / 2).copied()
}

fn measure(
    gpu: &Gpu,
    toiler: &Toiler<'_>,
    load: Load,
    shows: &[TrackGraph],
    requests: u32,
) -> Measured {
    let enough = AtomicBool::new(false);
    thread::scope(|scope| {
        for (lane, work, every) in load.toils() {
            let enough = &enough;
            scope.spawn(move || toiler.keep_busy(lane, work, every, enough));
        }
        // Нагрузка успевает встать в очередь раньше первого блока.
        thread::sleep(Duration::from_millis(100));
        let (mut delays, queue) = play(gpu, shows, requests);
        delays.sort_unstable();
        let reports = shows.iter().map(|show| show.graph().report()).collect();
        let card = shader_time(gpu, shows);
        enough.store(true, Ordering::Relaxed);
        Measured {
            delays,
            queue,
            reports,
            card,
        }
    })
}

/// Столько звучит один кусок: дольше его готовить нельзя.
fn request_length() -> Duration {
    Duration::from_secs(1) * REQUEST / RATE
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}

fn number(position: usize, usual: u32) -> u32 {
    std::env::args()
        .nth(position)
        .map_or(usual, |text| text.parse().expect("нужно число"))
}

fn main() {
    let mut settings = GraphSettings::default();
    let requests = number(1, USUAL_SECONDS).max(1) * RATE / REQUEST;
    settings.live.block_frames = number(2, settings.live.block_frames);
    let gpu = Gpu::headless(Validation::from_environment()).expect("нужен Vulkan 1.3");
    let toiler = Toiler::new(&gpu);
    println!("{}", gpu.card());
    println!("Полоса звука: {:?}", gpu.lane_seat(Lane::Sound));
    println!(
        "Кусок {REQUEST} отсчётов, {:.2} мс; блок графа {}, вперёд {}, срок {:.0} мс\n",
        milliseconds(request_length()),
        settings.live.block_frames,
        settings.live.blocks_ahead,
        milliseconds(settings.live.patience),
    );
    let bench = Bench {
        gpu: &gpu,
        toiler: &toiler,
        settings,
        requests,
    };
    bench.print_voices();
    bench.print_tracks();
    print_route(&gpu, settings);
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

struct Bench<'a> {
    gpu: &'a Gpu,
    toiler: &'a Toiler<'a>,
    settings: GraphSettings,
    requests: u32,
}

impl Bench<'_> {
    fn workshop(&self, engine: Engine) -> SoundWorkshop {
        match engine {
            Engine::Processor => SoundWorkshop::on_processor(self.settings),
            Engine::Card => SoundWorkshop::on_card(self.gpu.clone(), self.settings),
        }
    }

    /// Один граф, а голосов в нём всё больше.
    fn print_voices(&self) {
        println!(
            "| Считает | Голосов | Видеокарта занята | p50, мс | p95 | p99 | Худшее | Дольше куска | Опоздало блоков | \
             Подхватил процессор | Не посчитал никто | Шейдеры на отправку, мс |"
        );
        println!("|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
        for (engine, load) in runs() {
            for voices in VOICES {
                let shows = [show(&self.workshop(engine), voices)];
                let told = measure(self.gpu, self.toiler, load, &shows, self.requests);
                println!(
                    "| {} | {voices} | {} | {} | {} |",
                    engine.told(),
                    load.told(),
                    self.waits(&told),
                    blocks(engine, &told),
                );
            }
        }
    }

    /// Дорожек с графами всё больше, а отправок столько же.
    fn print_tracks(&self) {
        /// Голосов у каждой дорожки: столько бывает у обычного синтезатора.
        const VOICES_EACH: u32 = 8;
        println!(
            "\n| Считает | Дорожек с графами | Видеокарта занята | p50, мс | p95 | p99 | Худшее | Дольше куска | \
             Опоздало блоков | Подхватил процессор | Не посчитал никто | Шейдеры на отправку, мс | Отправок на кусок | \
             Самое большее в пути |"
        );
        println!("|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
        for (engine, load) in runs() {
            for count in TRACKS {
                let workshop = self.workshop(engine);
                let shows: Vec<TrackGraph> =
                    (0..count).map(|_| show(&workshop, VOICES_EACH)).collect();
                let told = measure(self.gpu, self.toiler, load, &shows, self.requests);
                println!(
                    "| {} | {count} | {} | {} | {} | {:.2} | {} |",
                    engine.told(),
                    load.told(),
                    self.waits(&told),
                    blocks(engine, &told),
                    told.queue.sent as f64 / f64::from(self.requests + 1),
                    told.queue.most_in_flight,
                );
            }
        }
    }

    fn waits(&self, told: &Measured) -> String {
        format!(
            "{:.3} | {:.3} | {:.3} | {:.3} | {} из {}",
            told.at(50),
            told.at(95),
            told.at(99),
            told.at(100),
            told.slow(),
            self.requests,
        )
    }
}

/// Процессору чужая работа видеокарты не мешает: его меряют один раз.
fn runs() -> [(Engine, Load); 3] {
    [
        (Engine::Processor, Load::Nothing),
        (Engine::Card, Load::Nothing),
        (Engine::Card, Load::PictureAndNetwork),
    ]
}

fn blocks(engine: Engine, told: &Measured) -> String {
    let covered = match engine {
        // У него эталон считает всё: подхватывать не у кого.
        Engine::Processor => 0,
        Engine::Card => told.sum(|report| report.reference_blocks),
    };
    format!(
        "{} | {covered} | {} | {}",
        told.sum(|report| report.late_blocks),
        told.sum(|report| report.missed_blocks),
        told.card
            .map_or("—".into(), |time| format!("{:.3}", milliseconds(time))),
    )
}

/// Путь одной секунды звука: что откуда куда переехало и какие места читал каждый проход.
fn print_route(gpu: &Gpu, settings: GraphSettings) {
    let show = show(&SoundWorkshop::on_card(gpu.clone(), settings), 1);
    let before = gpu.transfers();
    let montage = montage(std::slice::from_ref(&show));
    let mut second = vec![0.0; RATE as usize * 2];
    let mut mixer = AudioMixer::new();
    assert_eq!(mixer.mix(&montage, montage.audio, 0, &mut second), vec![]);
    gpu.wait_idle(WAIT).unwrap();
    let blocks = show.graph().report().card_blocks;
    println!("\nСекунда звука для файла, блоков: {blocks}. Копии:");
    for (direction, reason, moved) in gpu.transfers().since(&before).entries() {
        println!(
            "- {direction:?}, {}: {} раз, {} байт",
            reason.label(),
            moved.count,
            moved.bytes
        );
    }
    println!("- WithinCard нет в списке — между проходами звук не копируется");
    println!(
        "- дальше отсчёты идут процессором: микшер, буфер проигрывателя, буфер звуковой карты"
    );
    println!("Что делает драйвер внутри своей памяти, отсюда не видно: неизвестно.\n\nПроходы:");
    for pass in show.route(montage.audio).unwrap() {
        let places = |list: &[media_engine::audio::SoundPlace]| {
            let places = list
                .iter()
                .map(|place| format!("{:?} {:?}", place.store, place.bytes));
            places.collect::<Vec<_>>().join(", ")
        };
        println!(
            "- {}: читает [{}], пишет [{}], помнит [{}]",
            pass.label,
            places(&pass.hears),
            places(&pass.tells),
            places(&pass.keeps)
        );
    }
}
