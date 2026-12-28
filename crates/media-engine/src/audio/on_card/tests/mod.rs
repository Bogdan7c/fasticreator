//! Граф целиком: от описания узлов до отсчётов, которые получают плеер и файл.
//!
//! Допуски названы заранее и одинаковы во всех проверках. Громкость тестовых сигналов ограничена: ни один не
//! выходит за полный размах.
mod agreement;
mod chasing;
mod convoys;
mod copies;
mod crowds;
mod folders;
mod instruments;
mod lateness;
mod montages;
mod pressure;
mod returning;
mod sketch;
mod toil;
mod underway;

use super::*;
use crate::{test_support::own_gpu, timeline::AudioFormat};
use gpu::Gpu;
use sound::{
    Graph, Id, Link, Node, NodeFiles, NodeKey, Origin, Passage, Point, ProjectTime, SampleRate,
    Score, Strike,
};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

/// Насколько отсчёт видеокарты вправе отличаться от процессорного эталона: −114 дБ от полного размаха, вчетверо
/// тише последнего бита 16-битного звука. Место импульса проверяется точно, без допуска.
pub(super) const AGREEMENT: f32 = 2e-6;
/// Насколько звук с середины после прогрева вправе отличаться от сплошного: тише объявленной тишины, −80 дБ.
pub(super) const WARMED: f32 = 1e-4;

pub(super) const STEREO: AudioFormat = AudioFormat {
    sample_rate: 48_000,
    channels: 2,
};

pub(super) fn id(name: &str) -> Id {
    Id::new(name).unwrap()
}

pub(super) fn built_in(name: &str) -> Node {
    sound::built_in_node(id(name)).unwrap().clone()
}

/// Папка с образцами узлов, о которых ядро ничего не знает.
pub(super) fn sample_folder(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sound/samples")
        .join(name)
}

pub(super) fn from_folder(name: &str) -> Node {
    Node::from_files(NodeFiles::read(&sample_folder(name)).unwrap()).unwrap()
}

pub(super) const ENTRY: Origin = Origin::Entry;

pub(super) const fn node(key: u32) -> Origin {
    Origin::Node(NodeKey(key))
}

pub(super) fn link(from: Origin, to: u32, port: &str) -> Link {
    Link {
        from,
        to: NodeKey(to),
        port: id(port),
        passage: Passage::Instant,
    }
}

/// Узлы нумеруются с единицы по порядку, выход — последний.
pub(super) fn graph(nodes: Vec<Node>, links: Vec<Link>) -> Graph {
    let exit = NodeKey(nodes.len() as u32);
    Graph {
        nodes: (1..).map(NodeKey).zip(nodes).collect(),
        links,
        exit,
    }
}

/// Момент, в который звучит отсчёт.
pub(super) fn at(frame: i64, rate: u32) -> ProjectTime {
    SampleRate::new(rate).unwrap().start_of(frame)
}

pub(super) fn strike(number: u64, at: ProjectTime, strength: f32) -> Strike {
    Strike {
        id: number,
        at,
        strength,
    }
}

pub(super) fn point(at: ProjectTime, value: f32, course: sound::Course) -> Point {
    Point { at, value, course }
}

/// Синус → усиление → сведение с тем, что пришло снаружи.
pub(super) fn tone_over_entry() -> Graph {
    graph(
        vec![built_in("sine"), built_in("gain"), built_in("mixer")],
        vec![
            link(node(1), 2, "input"),
            link(node(2), 3, "first"),
            link(ENTRY, 3, "second"),
        ],
    )
}

pub(super) fn settings() -> GraphSettings {
    let mut settings = GraphSettings::default();
    // Программная видеокарта соседствует с десятком других проверок: обычных сроков ей мало.
    settings.live.patience = Duration::from_secs(1);
    settings.live.catch_up_patience = Duration::from_secs(1);
    settings.live.start_patience = Duration::from_secs(10);
    // Прогрев едет сразу, сколько его есть: дробление и вежливость к соседям проверяются отдельно.
    settings.live.warm_up_slice = Duration::from_secs(10);
    settings
}

pub(super) fn on_card(
    gpu: &Gpu,
    settings: GraphSettings,
    graph: &Graph,
    score: Score,
) -> TrackGraph {
    let workshop = SoundWorkshop::on_card(gpu.clone(), settings);
    TrackGraph::new(workshop.prepare(graph).unwrap(), score).unwrap()
}

pub(super) fn on_processor(settings: GraphSettings, graph: &Graph, score: Score) -> TrackGraph {
    let workshop = SoundWorkshop::on_processor(settings);
    TrackGraph::new(workshop.prepare(graph).unwrap(), score).unwrap()
}

/// Предсказуемый шум вполголоса; каналы разные.
pub(super) fn hiss(frame: i64, channel: usize) -> f32 {
    let mut mixed = (frame as u32).wrapping_mul(0x9e37_79b9) ^ (channel as u32 + 1) << 20;
    mixed = (mixed ^ (mixed >> 15)).wrapping_mul(0x2c1b_3c6d);
    mixed ^= mixed >> 13;
    (mixed >> 8) as f32 / 16_777_216.0 * 0.5 - 0.25
}

pub(super) const SILENCE: fn(i64, usize) -> f32 = |_, _| 0.0;

pub(super) fn listener(urgency: Urgency) -> Listener {
    Listener {
        urgency,
        ..Listener::default()
    }
}

/// Граф, которому вход дают кусками, как это делает микшер.
pub(super) struct Bench {
    pub(super) run: GraphRun,
    listener: Listener,
    format: AudioFormat,
    /// Следующий отсчёт входа.
    pub(super) fed: i64,
    ready: Vec<f32>,
}

impl Bench {
    pub(super) fn new(show: &TrackGraph, format: AudioFormat, urgency: Urgency) -> Self {
        Self::beside(show, format, &listener(urgency))
    }

    /// Граф, который делит запас времени и отправку с соседями по сведению.
    pub(super) fn beside(show: &TrackGraph, format: AudioFormat, listener: &Listener) -> Self {
        Self {
            run: GraphRun::new(show, format, listener).unwrap(),
            listener: listener.clone(),
            format,
            fed: 0,
            ready: Vec::new(),
        }
    }

    /// Пускает звучание с отсчёта `start`, прогрев считается сам.
    pub(super) fn begin(&mut self, start: i64, entry: impl Fn(i64, usize) -> f32) {
        self.listener.allowance.start(1.0);
        let from = start.saturating_sub(self.run.warm_up_before(start)).max(0);
        self.run.begin(from, start);
        self.fed = from;
        self.ready.clear();
        let unheard = (start - from) as usize;
        self.gather(unheard, 4096, entry);
        self.listener.convoy.depart();
    }

    pub(super) fn report(&self) -> GraphReport {
        self.run.report()
    }

    /// Следующие `frames` отсчётов звука; вход приходит кусками по `portion`. Сыгранное окупает ожидание.
    pub(super) fn take(
        &mut self,
        frames: usize,
        portion: usize,
        entry: impl Fn(i64, usize) -> f32,
    ) -> Vec<f32> {
        let sound = self.gather(frames, portion, entry);
        let rate = f64::from(self.format.sample_rate);
        let sounded = Duration::from_secs_f64(frames as f64 / rate);
        self.listener.allowance.earn(sounded);
        self.listener.convoy.depart();
        sound
    }

    /// То же, но запас ожидания пополняется по ходу, как у микшера, который просит звук небольшими кусками.
    pub(super) fn take_as_played(
        &mut self,
        frames: usize,
        entry: impl Fn(i64, usize) -> f32,
    ) -> Vec<f32> {
        const REQUEST: usize = 512;
        let mut told = Vec::new();
        while told.len() < frames * usize::from(self.format.channels) {
            told.extend(self.take(REQUEST, 128, &entry));
        }
        told.truncate(frames * usize::from(self.format.channels));
        told
    }

    fn gather(
        &mut self,
        frames: usize,
        portion: usize,
        entry: impl Fn(i64, usize) -> f32,
    ) -> Vec<f32> {
        let channels = usize::from(self.format.channels);
        while self.ready.len() < frames * channels {
            let places = self.fed..self.fed + portion as i64;
            let sound = places.flat_map(|frame| (0..channels).map(move |channel| (frame, channel)));
            let sound: Vec<f32> = sound
                .map(|(frame, channel)| entry(frame, channel))
                .collect();
            self.run.process(&sound, &mut self.ready).unwrap();
            self.fed += portion as i64;
        }
        self.ready.drain(..frames * channels).collect()
    }

    /// Показывает свежий граф посреди звучания.
    pub(super) fn show(&mut self, show: &TrackGraph) {
        self.run.show(show, &mut self.ready).unwrap();
    }
}

/// Весь звук графа с начала.
pub(super) fn heard(
    show: &TrackGraph,
    format: AudioFormat,
    frames: usize,
    entry: impl Fn(i64, usize) -> f32,
) -> Vec<f32> {
    let mut bench = Bench::new(show, format, Urgency::File);
    bench.begin(0, &entry);
    bench.take(frames, 1024, entry)
}

/// Самое большое расхождение и место, где оно.
pub(super) fn apart(one: &[f32], other: &[f32]) -> (f32, usize) {
    assert_eq!(one.len(), other.len());
    let pairs = one.iter().zip(other).enumerate();
    let apart = pairs.map(|(place, (one, other))| ((one - other).abs(), place));
    apart.fold(
        (0.0, 0),
        |worst, next| if next.0 > worst.0 { next } else { worst },
    )
}

#[track_caller]
pub(super) fn assert_close(one: &[f32], other: &[f32], limit: f32, about: &str) {
    let (worst, place) = apart(one, other);
    assert!(
        worst <= limit,
        "{about}: расхождение {worst:e} в значении {place}, можно {limit:e}"
    );
}

pub(super) fn loudest(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |top, one| top.max(one.abs()))
}

/// Самый большой скачок от отсчёта к отсчёту в левом канале.
pub(super) fn steepest(sound: &[f32]) -> f32 {
    let left: Vec<f32> = sound.iter().step_by(2).copied().collect();
    let steps = left.windows(2).map(|pair| (pair[1] - pair[0]).abs());
    steps.fold(0.0, f32::max)
}

/// Весь звук посчитала видеокарта: эталон, который молча её подменил, скрыл бы её ошибку.
#[track_caller]
pub(super) fn assert_only_the_card(show: &TrackGraph) {
    let report = show.graph().report();
    let others = [
        report.late_blocks,
        report.reference_blocks,
        report.missed_blocks,
    ];
    assert_eq!(others, [0; 3], "{report:?}");
    assert!(report.card_blocks > 0);
}

#[track_caller]
pub(super) fn assert_lawful(gpu: &Gpu) {
    gpu.wait_idle(Duration::from_secs(20)).unwrap();
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

pub(super) fn card() -> Gpu {
    own_gpu()
}
