//! Успевают ли кадры: сколько стоит каждый и сколько пришлось пропустить.
use super::session::PictureJob;
use crate::{render::RenderedFrame, time::MediaTime};
use gpu::{Gpu, Lane, Submission, Timing, TimingFeed};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// Больше незабранных замеров не копим: окно может быть свёрнуто.
const MOST_COSTS: usize = 600;
/// Кадры, время которых видеокарта ещё не сообщила. Больше — значит, она уже не сообщит.
const MOST_WAITING: usize = 16;

/// Цена кадра, нарисованного целиком вживую.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameCost {
    pub at: MediaTime,
    /// То из двух, что дольше: подготовка вместе с декодированием или видеокарта. Когда кадры идут
    /// подряд, эти работы перекрываются.
    pub time: Duration,
}

/// Что накопилось с прошлого раза.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PaceNews {
    pub costs: Vec<FrameCost>,
    /// Где кадры проигрывания не успели нарисовать.
    pub missed: Vec<Missed>,
}

/// Перед кадром `at` пропало `frames` кадров подряд.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Missed {
    pub at: MediaTime,
    pub frames: u64,
}

#[derive(Default)]
pub(super) struct PaceLog(PaceNews);

impl PaceLog {
    pub(super) fn take(&mut self) -> PaceNews {
        std::mem::take(&mut self.0)
    }

    pub(super) fn add_costs(&mut self, costs: impl IntoIterator<Item = FrameCost>) {
        self.0.costs.extend(costs);
        let extra = self.0.costs.len().saturating_sub(MOST_COSTS);
        self.0.costs.drain(..extra);
    }

    /// Нарисован кадр `index`, а перед ним — `last`. Между ними должно быть ровно `step`. Отвечает, сколько пропало.
    pub(super) fn drawn(&mut self, last: Option<i64>, index: i64, step: i64, at: MediaTime) -> u64 {
        let Some(last) = last else {
            return 0;
        };
        let skipped = ((index - last).abs() / step.max(1) - 1).max(0);
        let frames = skipped.unsigned_abs();
        if frames > 0 && self.0.missed.len() < MOST_COSTS {
            self.0.missed.push(Missed { at, frames });
        }
        frames
    }
}

struct Waiting {
    at: MediaTime,
    prepared: Duration,
    submission: Submission,
}

/// Меряет кадры проигрывания. Кадр на паузе не меряется: он часто первый после прыжка, и его время
/// ничего не говорит о ходе. Замеры видеокарты берёт из своей подписки: другим читателям она не мешает.
pub(super) struct Stopwatch {
    gpu: Gpu,
    /// Появляется с первым кадром проигрывания: до него мерить нечего.
    feed: Option<TimingFeed>,
    started: Option<(MediaTime, Instant)>,
    waiting: VecDeque<Waiting>,
}

impl Stopwatch {
    pub(super) fn new(gpu: Gpu) -> Self {
        Self {
            gpu,
            feed: None,
            started: None,
            waiting: VecDeque::new(),
        }
    }

    pub(super) fn start(&mut self, job: &PictureJob) {
        let is_playing = job.is_playing();
        if is_playing {
            // Только полоса кадра: замеры звука заставляли бы его поток читать отметки времени и опаздывать.
            self.feed
                .get_or_insert_with(|| {
                    self.gpu
                        .watch_lanes(&[Lane::Picture], TimingFeed::USUAL_DEPTH)
                })
                .resume();
        } else if let Some(feed) = &self.feed {
            // Последние кадры перед паузой ещё не посчитаны: их замеры придут и без новых просьб.
            feed.pause();
        }
        self.started = is_playing.then(|| (job.at, Instant::now()));
    }

    pub(super) fn stop(&mut self, frame: Option<&RenderedFrame>) {
        let Some((at, started)) = self.started.take() else {
            return;
        };
        // Кадр со склейкой дёшев именно благодаря ей: о живом счёте он не расскажет.
        let live = frame.filter(|frame| frame.stacked == 0);
        if let Some(submission) = live.and_then(|frame| frame.submission) {
            if self.waiting.len() == MOST_WAITING {
                self.waiting.pop_front();
            }
            self.waiting.push_back(Waiting {
                at,
                prepared: started.elapsed(),
                submission,
            });
        }
    }

    /// Кадры, о которых видеокарта уже рассказала. `seen` слышит каждый замер, даже если цены у этого кадра нет.
    pub(super) fn finished(&mut self, mut seen: impl FnMut(&Timing)) -> Vec<FrameCost> {
        let Some(feed) = self.feed.as_ref().filter(|_| !self.waiting.is_empty()) else {
            return Vec::new();
        };
        let mut costs = Vec::new();
        // Вытесненный замер значит кадр без цены: из ожидания он уйдёт сам, как и пропавший.
        for timing in feed.take().timings {
            seen(&timing);
            let mine = |frame: &Waiting| frame.submission == timing.submission;
            let Some(place) = self.waiting.iter().position(mine) else {
                continue;
            };
            if let Some(frame) = self.waiting.remove(place) {
                let drawn = timing
                    .spans
                    .iter()
                    .map(|span| span.milliseconds)
                    .sum::<f64>();
                let drawn = Duration::from_secs_f64(drawn / 1000.0);
                costs.push(FrameCost {
                    at: frame.at,
                    time: frame.prepared.max(drawn),
                });
            }
        }
        costs
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        playback::Player,
        test_support::{CANVAS, clip, own_gpu, range, seconds, segment, solid, timeline},
        timeline::{VisualContent, VisualStyle},
    };
    use std::sync::Arc;

    /// Цены кадров доходят до приложения, даже когда замеры той же видеокарты всё время читает кто-то ещё, и он тоже
    /// видит каждый оценённый кадр.
    #[test]
    fn another_reader_does_not_take_the_prices() {
        const ENOUGH: usize = 6;
        let gpu = own_gpu();
        let observer = gpu.watch_timings(TimingFeed::USUAL_DEPTH);
        let picture = VisualContent::Media(segment(solid("808080"), 0.0));
        let mut long = clip(1, picture, VisualStyle::default());
        long.range = range(0.0, 60.0);
        let mut montage = timeline(vec![vec![long]]);
        montage.duration = seconds(60.0);
        let player = Player::new(gpu.clone(), Arc::new(montage), CANVAS, Arc::new(|| {})).unwrap();
        // Быстрее четырёхкратного звук молчит, и звуковая карта проверке не нужна.
        player.play(8.0);
        let deadline = Instant::now() + Duration::from_secs(20);
        let (mut prices, mut seen) = (Vec::new(), 0);
        while prices.len() < ENOUGH {
            assert!(Instant::now() < deadline, "цен только {}", prices.len());
            let measured = observer.take().timings;
            let drawn = |timing: &&Arc<gpu::Timing>| {
                timing.lane() == Lane::Picture && !timing.spans.is_empty()
            };
            seen += measured.iter().filter(drawn).count();
            prices.extend(player.poll().pace.costs);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(prices.iter().all(|price| price.time > Duration::ZERO));
        assert!(seen >= ENOUGH, "второй читатель увидел {seen}");
        drop(player);
        assert_eq!(gpu.complaints(), Vec::<String>::new());
    }

    #[test]
    fn skipped_frames_are_counted_at_any_speed() {
        let mut log = PaceLog::default();
        let mut missed = |last, index, step| {
            log.drawn(last, index, step, MediaTime::from_ticks(index));
            log.take()
                .missed
                .iter()
                .map(|missed| missed.frames)
                .sum::<u64>()
        };
        assert_eq!(missed(None, 40, 1), 0);
        assert_eq!(missed(Some(40), 41, 1), 0);
        assert_eq!(missed(Some(41), 45, 1), 3);
        // Вдвое быстрее каждый второй кадр пропускают нарочно.
        assert_eq!(missed(Some(45), 47, 2), 0);
        assert_eq!(missed(Some(47), 51, 2), 1);
        // Назад считается так же.
        assert_eq!(missed(Some(51), 48, 1), 2);
    }
}
