//! Сколько стоит граф звука и успевает ли он к сроку: процессор против видеокарты, один голос и много, видеокарта
//! свободна и занята.
//!
//! Мерит тот же путь, которым звук идёт в плеере: дорожка с графом, микшер, блоки по расписанию. Звуковая карта не
//! нужна, в колонках тихо. Вторая таблица — то же для многих дорожек, у каждой свой граф. Третья — инструменты и
//! обработки по одному, четвёртая — набросок ролика целиком, в самом густом его месте. Запуск:
//! `cargo run --release -p media-engine --example sound_graph_cost [секунд на строку] [отсчётов в блоке графа] [таблица]`.
//! Таблица одна из `voices`, `tracks`, `nodes`, `song`, `route`; без неё — все.
//!
//! «Кадр» и «нейросеть» здесь изображает счёт на соседних полосах. Настоящую нагрузку — 4K-видео, физику, экспорт —
//! даёт сам редактор: его запускают рядом, а замер идёт в строках «ничем».
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]
mod instruments;
mod measure;
#[path = "../../../sound/samples/sketch/mod.rs"]
mod sketch;
mod toil;

use gpu::Lane;
use measure::{Measured, Played, measure, milliseconds, montage, request_length};
use media_engine::{
    Gpu, Validation,
    audio::{AudioMixer, GraphSettings, SoundWorkshop, TrackGraph},
};
use sound::{Course, Graph, Id, Link, NodeKey, Origin, Passage, Point, ProjectTime, Score};
use std::time::Duration;
use toil::{Load, Toiler};

const RATE: u32 = 48_000;
/// Столько отсчётов поток звука просит за раз.
const REQUEST: u32 = 512;
const USUAL_SECONDS: u32 = 3;
const VOICES: [u32; 4] = [1, 32, 256, 1024];
const TRACKS: [usize; 4] = [1, 8, 32, 64];
const WAIT: Duration = Duration::from_secs(20);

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
    let wanted = std::env::args().nth(3);
    let is_wanted = |table: &str| wanted.as_deref().is_none_or(|wanted| wanted == table);
    if is_wanted("voices") {
        bench.print_voices();
    }
    if is_wanted("tracks") {
        bench.print_tracks();
    }
    if is_wanted("nodes") {
        bench.print_nodes();
    }
    if is_wanted("song") {
        bench.print_song();
    }
    if is_wanted("route") {
        print_route(&gpu, settings);
    }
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
                let told = self.measure(load, &shows, 0);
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
                let told = self.measure(load, &shows, 0);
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

    fn measure(&self, load: Load, shows: &[TrackGraph], from_second: u32) -> Measured {
        let played = Played { shows, from_second };
        measure(self.gpu, self.toiler, load, played, self.requests)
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
