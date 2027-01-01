//! Играет монтаж по расписанию проигрывателя и меряет, сколько поток звука ждал каждый кусок.
use super::{RATE, REQUEST, WAIT};
use crate::toil::{Load, Toiler};
use gpu::{Gpu, Lane, TimingFeed};
use media_engine::{
    audio::{AudioMixer, GraphReport, TrackGraph, Urgency},
    time::{FrameRate, MediaTime},
    timeline::*,
};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

/// По дорожке на граф. Вместе они не громче одной.
pub fn montage(shows: &[TrackGraph]) -> Timeline {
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
        contents: Default::default(),
        echoes: Vec::new(),
    }
}

/// Как начался звук, считая от нажатия на «играть».
#[derive(Clone, Copy, Default)]
pub struct Opening {
    /// Когда готов первый кусок, в котором что-то слышно. `None` — за весь прогон не было ни звука.
    pub sounded: Option<Duration>,
    /// Когда звук стал точным и больше таким быть не переставал. До этого в нём не хватало хвостов того, что играло
    /// раньше места пуска. `None` — за прогон не стал.
    pub exact: Option<Duration>,
}

pub struct Measured {
    /// Сколько поток звука ждал каждый кусок, от быстрых к медленным.
    delays: Vec<Duration>,
    pub opening: Opening,
    pub queue: Queue,
    reports: Vec<GraphReport>,
    /// Сколько видеокарта считала одну отправку.
    pub card: Option<Duration>,
}

impl Measured {
    /// Сколько ждали кусок в `share` случаях из ста, в миллисекундах.
    pub fn at(&self, share: usize) -> f64 {
        milliseconds(self.delays[(self.delays.len() - 1) * share / 100])
    }

    /// Сколько кусков готовили дольше, чем они звучат.
    pub fn slow(&self) -> usize {
        let slow = self.delays.iter();
        slow.filter(|delay| **delay > request_length()).count()
    }

    /// Сколько поток звука за всё время простоял, ожидая видеокарту.
    pub fn waited(&self) -> Duration {
        let graphs = self.reports.iter();
        graphs.map(|report| report.waited).sum()
    }

    pub fn sum(&self, blocks: impl Fn(&GraphReport) -> u64) -> u64 {
        self.reports.iter().map(blocks).sum()
    }
}

/// Что видела очередь звука.
#[derive(Clone, Copy, Default)]
pub struct Queue {
    /// Сколько отправок ушло за всё время, вместе с пуском.
    pub sent: u64,
    /// Сколько их самое большее было в пути.
    pub most_in_flight: u64,
}

/// Что играть: графы, каждый на своей дорожке, и с какой секунды.
#[derive(Clone, Copy)]
pub struct Played<'a> {
    pub shows: &'a [TrackGraph],
    pub from_second: u32,
}

/// Тише этого в куске ничего не слышно.
const AUDIBLE: f32 = 1e-4;

/// Следит, с какого куска звук пошёл и с какого он точен.
struct Watch<'a> {
    shows: &'a [TrackGraph],
    began: Instant,
    inexact: u64,
    opening: Opening,
}

impl<'a> Watch<'a> {
    fn new(shows: &'a [TrackGraph]) -> Self {
        Self {
            shows,
            began: Instant::now(),
            inexact: inexact_blocks(shows),
            opening: Opening::default(),
        }
    }

    fn hear(&mut self, block: &[f32]) {
        let now = self.began.elapsed();
        if self.opening.sounded.is_none() && block.iter().any(|sample| sample.abs() > AUDIBLE) {
            self.opening.sounded = Some(now);
        }
        let inexact = inexact_blocks(self.shows);
        let is_exact = std::mem::replace(&mut self.inexact, inexact) == inexact;
        self.opening.exact = is_exact.then(|| self.opening.exact.unwrap_or(now));
    }
}

/// Сколько блоков прозвучало не так, как в файле: без старых хвостов или никак.
fn inexact_blocks(shows: &[TrackGraph]) -> u64 {
    let reports = shows.iter().map(|show| show.graph().report());
    reports
        .map(|report| report.rough_blocks + report.missed_blocks)
        .sum()
}

/// Просит звук кусками по расписанию проигрывателя. Возвращает, сколько ждали каждый кусок и как звук начался.
fn play(gpu: &Gpu, played: Played<'_>, requests: u32) -> (Vec<Duration>, Opening, Queue) {
    let Played { shows, from_second } = played;
    let first = i64::from(from_second) * i64::from(RATE);
    let montage = montage(shows);
    let mut mixer = AudioMixer::new();
    mixer.set_urgency(Urgency::Live);
    let mut block = vec![0.0; REQUEST as usize * 2];
    let before = gpu.progress(Lane::Sound).unwrap().sent;
    let mut queue = Queue::default();
    let mut watch = Watch::new(shows);
    // Первый кусок занимает память и прогревается: в плеере это время до пуска.
    assert_eq!(
        mixer.mix(&montage, montage.audio, first, &mut block),
        vec![]
    );
    watch.hear(&block);
    let began = Instant::now();
    let delays = (1..=requests)
        .map(|request| {
            let due = began + request_length() * request;
            thread::sleep(due.saturating_duration_since(Instant::now()));
            let asked = Instant::now();
            let start = first + i64::from(request) * i64::from(REQUEST);
            let issues = mixer.mix(&montage, montage.audio, start, &mut block);
            let delay = asked.elapsed();
            assert_eq!(issues, vec![]);
            watch.hear(&block);
            let in_flight = gpu.progress(Lane::Sound).unwrap().in_flight();
            queue.most_in_flight = queue.most_in_flight.max(in_flight);
            delay
        })
        .collect();
    gpu.wait_idle(WAIT).unwrap();
    gpu.tidy_sound();
    queue.sent = gpu.progress(Lane::Sound).unwrap().sent - before;
    (delays, watch.opening, queue)
}

/// Сколько видеокарта считает обычную отправку. Отдельным прогоном: чтение отметок времени у некоторых драйверов ждёт
/// всю очередь и испортило бы замер сроков.
fn shader_time(gpu: &Gpu, played: Played<'_>) -> Option<Duration> {
    const REQUESTS: u32 = 20;
    let feed = gpu.watch_lanes(&[Lane::Sound], TimingFeed::USUAL_DEPTH);
    play(gpu, played, REQUESTS);
    let timings = feed.take().timings;
    let mut own: Vec<Duration> = timings.iter().map(|timing| timing.busy()).collect();
    own.sort_unstable();
    own.get(own.len() / 2).copied()
}

pub fn measure(
    gpu: &Gpu,
    toiler: &Toiler<'_>,
    load: Load,
    played: Played<'_>,
    requests: u32,
) -> Measured {
    let enough = AtomicBool::new(false);
    thread::scope(|scope| {
        for toil in load.toils() {
            let enough = &enough;
            scope.spawn(move || toiler.keep_busy(toil, enough));
        }
        // Нагрузка успевает встать в очередь раньше первого блока.
        thread::sleep(Duration::from_millis(100));
        let (mut delays, opening, queue) = play(gpu, played, requests);
        delays.sort_unstable();
        let reports = played
            .shows
            .iter()
            .map(|show| show.graph().report())
            .collect();
        let card = shader_time(gpu, played);
        enough.store(true, Ordering::Relaxed);
        Measured {
            delays,
            opening,
            queue,
            reports,
            card,
        }
    })
}

/// Столько звучит один кусок: дольше его готовить нельзя.
pub fn request_length() -> Duration {
    Duration::from_secs(1) * REQUEST / RATE
}

pub fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1e3
}
