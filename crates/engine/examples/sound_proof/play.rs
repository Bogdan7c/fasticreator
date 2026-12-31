//! Играет сцену настоящим проигрывателем и собирает увиденное: журнал, счётчики карты, показанные кадры. Судить об этом — дело [`judge`](crate::judge).
use crate::{
    drift::Beat,
    keys::Speakers,
    listener::{Heard, Listener},
    neighbours::Done,
    scenes::{Hold, Scene},
};
use gpu::{Lane, TimingFeed, TransferReport};
use media_engine::{
    Gpu,
    audio::{CardReport, GraphReport, TrackGraph},
    playback::{
        Player, PlayerStatus, SOUND_STOCK,
        stand::{StandCard, player_of, take_a_frame_and_hold},
    },
    time::MediaTime,
    timeline::{AudioEffect, MasterOutput, Material, PixelSize, Timeline},
};
use std::{
    num::NonZeroUsize,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};
use trace::{Moment, Recorder};

/// Громче этого настоящая карта ничего не получит: −40 дБ.
pub const QUIET: f32 = 0.01;
/// Дольше пуска не ждут: звука не будет.
const OPENING: Duration = Duration::from_secs(30);
/// Запас ещё наполняется, а видеокарта просыпается: это не обычная игра.
const SETTLING: Duration = Duration::from_millis(700);
/// Как часто заглядывать к проигрывателю: чаще вызовов карты и кадров.
const GLANCE: Duration = Duration::from_millis(1);
/// Как часто забирать журнал.
const LISTENING: Duration = Duration::from_millis(100);
/// Сколько играть ещё раз, чтобы узнать время видеокарты. Чтение её отметок у некоторых драйверов ждёт очередь и испортило бы сроки.
const TIMING: Duration = Duration::from_secs(2);
/// Подставная карта помнит столько: больше никто не спрашивает.
const REMEMBERED: Duration = Duration::from_secs(5);
const WAIT: Duration = Duration::from_secs(20);

/// На чём играют.
pub struct Stage<'a> {
    pub gpu: &'a Gpu,
    pub recorder: &'a Recorder,
    pub speakers: Speakers,
    /// Подставная карта, если играют на ней.
    pub stand: StandCard,
    pub output: PixelSize,
}

/// Время одной отправки звука на видеокарте.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Errand {
    /// Сколько она стояла в очереди.
    pub queued: Duration,
    /// Сколько считалась.
    pub busy: Duration,
}

/// Что не прочиталось и не нарисовалось. Сцена без своего видео или музыки — уже не та, что названа, и числа её ничего не доказывают.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Losses {
    pub frames: usize,
    /// Из них кадры, где хоть одного слоя нет.
    pub broken_frames: usize,
    /// Причина первого такого кадра.
    pub picture: Option<String>,
    /// Беды звука: каждая однажды.
    pub sound: Vec<String>,
}

/// Всё, что увидели, пока играла сцена.
#[derive(Clone, Debug)]
pub struct Observed {
    /// Сколько секунд звука взяла карта.
    pub seconds: f64,
    /// Частота карты.
    pub sample_rate: u32,
    /// От «играть» до первого отсчёта, который взяла карта.
    pub opening: Duration,
    pub heard: Heard,
    /// С этого мига игра шла обычным ходом: раньше запас ещё наполнялся.
    pub settled: Moment,
    /// Системное время и сколько к нему сыграла карта.
    pub card: Vec<Beat>,
    /// Системное время и на сколько звук впереди показанного кадра.
    pub picture: Vec<Beat>,
    pub losses: Losses,
    pub report: CardReport,
    pub graphs: Vec<GraphReport>,
    pub transfers: TransferReport,
    /// Пусто — видеокарта о времени не говорит или графов нет.
    pub errands: Vec<Errand>,
    pub neighbours: Vec<Result<Done, String>>,
}

/// Тише [`QUIET`] весь монтаж, что бы в нём ни звучало: и громкость, и предел общего выхода.
fn quieted(timeline: Timeline) -> Timeline {
    let MasterOutput { gain, ceiling } = timeline.master;
    Timeline {
        master: MasterOutput {
            gain: gain * QUIET,
            ceiling: ceiling.min(1.0) * QUIET,
        },
        ..timeline
    }
}

/// Графы монтажа вместе с теми, что внутри составных клипов. Копия графа указывает на те же счётчики.
fn graphs_of(timeline: &Timeline) -> Vec<TrackGraph> {
    // Графы у клипа не меняются со временем: оживают только их ручки.
    let start = MediaTime::ZERO;
    let tracks = timeline.audio_tracks.iter().map(|track| &track.effects);
    let clips = timeline.audio_clips.iter().map(|clip| &clip.effects);
    let layers = timeline.audio_layers.iter().map(|layer| &layer.effects);
    let effects = tracks.chain(clips).chain(layers);
    let own = effects
        .flat_map(|effects| effects.at(start).into_owned())
        .filter_map(|effect| match effect {
            AudioEffect::Graph(show) => Some(show),
            _ => None,
        });
    let inner = timeline.audio_clips.iter();
    let inner = inner.filter_map(|clip| match &clip.segment.material {
        Material::Montage(inner) => Some(graphs_of(inner)),
        Material::File(_) | Material::Silence => None,
    });
    own.chain(inner.flatten()).collect()
}

impl Stage<'_> {
    /// Монтаж, каким его получит карта. Другой дороги к ней у замера нет, и настоящая слышит только тихое.
    pub fn for_card(&self, timeline: Timeline) -> Arc<Timeline> {
        Arc::new(match self.speakers {
            Speakers::Stand => timeline,
            Speakers::System => quieted(timeline),
        })
    }

    /// Проигрыватель на выбранной карте.
    pub fn player(&self, timeline: Timeline) -> Result<Player, String> {
        let timeline = self.for_card(timeline);
        match self.speakers {
            Speakers::Stand => {
                self.stand.remember_only(REMEMBERED);
                let first = Timeline::clone(&timeline);
                let player = player_of(&self.stand, self.gpu.clone(), first, Arc::new(|| {}));
                player.set_content(timeline, self.output);
                Ok(player)
            }
            Speakers::System => {
                Player::new(self.gpu.clone(), timeline, self.output, Arc::new(|| {}))
                    .map_err(|error| format!("проигрыватель не завёлся: {error}"))
            }
        }
    }

    /// Правка монтажа, который уже играет.
    pub fn show(&self, player: &Player, timeline: Timeline) {
        player.set_content(self.for_card(timeline), self.output);
    }

    pub fn play(&self, scene: Scene, length: Duration) -> Result<Observed, String> {
        let Scene {
            film,
            from,
            neighbours,
            hold,
            ..
        } = scene;
        let timeline = &film.timeline;
        let enough = AtomicBool::new(false);
        thread::scope(|scope| {
            let works: Vec<_> = neighbours
                .into_iter()
                .map(|neighbour| scope.spawn(|| neighbour.work(self.gpu, &enough)))
                .collect();
            let observed = self.observe(timeline, from, length, hold);
            enough.store(true, Ordering::Relaxed);
            let done = works.into_iter().map(|work| {
                let crashed = |_| Err("сосед упал".to_owned());
                work.join().unwrap_or_else(crashed)
            });
            let neighbours = done.collect();
            observed.map(|observed| Observed {
                neighbours,
                ..observed
            })
        })
    }

    fn observe(
        &self,
        timeline: &Timeline,
        from: MediaTime,
        length: Duration,
        hold: Option<Hold>,
    ) -> Result<Observed, String> {
        let transfers = self.gpu.transfers();
        let graphs = graphs_of(timeline);
        let before: Vec<GraphReport> = graphs.iter().map(|show| show.graph().report()).collect();
        let player = self.player(timeline.clone())?;
        let mut listener = Listener::new(self.recorder);
        player.seek(from);
        let ordered = Instant::now();
        player.play(1.0);
        let opening = wait_for_sound(&player, ordered)?;
        let settled = self.recorder.moment(Instant::now() + SETTLING);
        let mut watch = Watch::new(ordered);
        let mut listened = Instant::now();
        let mut held = Instant::now();
        while ordered.elapsed() < length + opening {
            watch.look(&player);
            if listened.elapsed() >= LISTENING {
                listener.listen();
                listened = Instant::now();
            }
            if let Some(hold) = hold.filter(|hold| held.elapsed() >= hold.every) {
                held = Instant::now();
                take_a_frame_and_hold(&player, hold.during);
            }
            thread::sleep(GLANCE);
        }
        player.pause();
        let report = settle(&player);
        // Последний запуск ещё цел: пауза его не кончает.
        let run = report.run.ok_or("карта потеряла запуск посреди замера")?;
        drop(player);
        let heard = listener.finish();
        self.gpu
            .wait_idle(WAIT)
            .map_err(|error| error.to_string())?;
        let after = graphs.iter().map(|show| show.graph().report());
        Ok(Observed {
            seconds: run.frames as f64 / f64::from(run.sample_rate),
            sample_rate: run.sample_rate,
            opening,
            heard,
            settled,
            card: watch.card,
            picture: watch.picture,
            losses: watch.losses,
            report,
            graphs: after
                .zip(before)
                .map(|(now, then)| since(now, then))
                .collect(),
            transfers: self.gpu.transfers().since(&transfers),
            errands: if graphs.is_empty() {
                Vec::new()
            } else {
                self.time_errands(timeline, from)?
            },
            neighbours: Vec::new(),
        })
    }

    /// Играет ещё немного, на этот раз с отметками времени.
    fn time_errands(&self, timeline: &Timeline, from: MediaTime) -> Result<Vec<Errand>, String> {
        const DEPTH: NonZeroUsize = NonZeroUsize::new(4_096).unwrap();
        let feed: TimingFeed = self.gpu.watch_lanes(&[Lane::Sound], DEPTH);
        let player = self.player(timeline.clone())?;
        player.seek(from);
        player.play(1.0);
        wait_for_sound(&player, Instant::now())?;
        thread::sleep(TIMING);
        drop(player);
        self.gpu
            .wait_idle(WAIT)
            .map_err(|error| error.to_string())?;
        self.gpu.tidy_sound();
        let timings = feed.take().timings;
        let errands = timings.iter().filter_map(|timing| {
            let began = timing.spans.iter().filter_map(|span| timing.moments(span));
            let began = began.map(|moments| moments.begin.at).min()?;
            Some(Errand {
                queued: began.saturating_duration_since(timing.sent),
                busy: timing.busy(),
            })
        });
        Ok(errands.collect())
    }
}

/// Счётчики одного прогона: у графа они растут, сколько бы раз его ни играли.
fn since(now: GraphReport, then: GraphReport) -> GraphReport {
    GraphReport {
        card_blocks: now.card_blocks - then.card_blocks,
        late_blocks: now.late_blocks - then.late_blocks,
        reference_blocks: now.reference_blocks - then.reference_blocks,
        missed_blocks: now.missed_blocks - then.missed_blocks,
        rough_blocks: now.rough_blocks - then.rough_blocks,
        handovers: now.handovers - then.handovers,
        snapshots_taken: now.snapshots_taken - then.snapshots_taken,
        snapshots_recalled: now.snapshots_recalled - then.snapshots_recalled,
        ..now
    }
}

/// Ждёт первого отсчёта, который взяла карта. Отвечает, сколько прошло с приказа.
pub fn wait_for_sound(player: &Player, ordered: Instant) -> Result<Duration, String> {
    loop {
        if player.card_report().run.is_some_and(|run| run.frames > 0) {
            return Ok(ordered.elapsed());
        }
        if let Some(error) = player.poll().device_error {
            return Err(format!("карта не играет: {error}"));
        }
        if ordered.elapsed() > OPENING {
            return Err(format!("звука нет уже {} с", OPENING.as_secs()));
        }
        thread::sleep(GLANCE);
    }
}

/// Дожидается, пока карта после паузы доиграет край: до тех пор счётчики ещё растут.
fn settle(player: &Player) -> CardReport {
    let mut last = player.card_report();
    loop {
        thread::sleep(SOUND_STOCK / 5);
        let now = player.card_report();
        if now == last {
            return now;
        }
        last = now;
    }
}

/// Смотрит на карту и на показанные кадры.
struct Watch {
    ordered: Instant,
    card: Vec<Beat>,
    picture: Vec<Beat>,
    losses: Losses,
}

impl Watch {
    fn new(ordered: Instant) -> Self {
        Self {
            ordered,
            card: Vec::new(),
            picture: Vec::new(),
            losses: Losses::default(),
        }
    }

    /// Запоминает беды, о которых проигрыватель говорит человеку в окне.
    fn note_losses(&mut self, status: &PlayerStatus) {
        if let Some(frame) = &status.frame {
            self.losses.frames += 1;
            if let Some(issue) = frame.issues.first() {
                self.losses.broken_frames += 1;
                let first = &mut self.losses.picture;
                first.get_or_insert_with(|| issue.error.to_string());
            }
        }
        for issue in &status.sound_issues {
            let told = issue.error.to_string();
            if !self.losses.sound.contains(&told) {
                self.losses.sound.push(told);
            }
        }
    }

    fn look(&mut self, player: &Player) {
        let status = player.poll();
        self.note_losses(&status);
        let report = player.card_report();
        let at = self.ordered.elapsed().as_secs_f64();
        let Some(run) = report.run else {
            return;
        };
        let rate = f64::from(run.sample_rate);
        self.card.push(Beat {
            at,
            shows: run.frames as f64 / rate,
        });
        if let Some(frame) = status.frame {
            // Слышно то, что карта взяла чуть раньше: на столько, сколько назвала она сама.
            let latency = report.named_latency.unwrap_or_default().as_secs_f64();
            let heard = run.place() as f64 / rate - latency;
            self.picture.push(Beat {
                at,
                shows: heard - frame.at.as_secs_f64(),
            });
        }
    }
}
