//! Успевают ли кадры: сколько стоит каждый и сколько пришлось пропустить.
use super::session::PictureJob;
use crate::{render::RenderedFrame, time::MediaTime};
use gpu::{Gpu, Submission};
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

    /// Нарисован кадр `index`, а перед ним — `last`. Между ними должно быть ровно `step`.
    pub(super) fn drawn(&mut self, last: Option<i64>, index: i64, step: i64, at: MediaTime) {
        let Some(last) = last else {
            return;
        };
        let skipped = ((index - last).abs() / step.max(1) - 1).max(0);
        if skipped > 0 && self.0.missed.len() < MOST_COSTS {
            self.0.missed.push(Missed {
                at,
                frames: skipped.unsigned_abs(),
            });
        }
    }
}

struct Waiting {
    at: MediaTime,
    prepared: Duration,
    submission: Submission,
}

/// Меряет кадры проигрывания. Кадр на паузе не меряется: он часто первый после прыжка, и его время
/// ничего не говорит о ходе.
pub(super) struct Stopwatch {
    gpu: Gpu,
    started: Option<(MediaTime, Instant)>,
    waiting: VecDeque<Waiting>,
}

impl Stopwatch {
    pub(super) fn new(gpu: Gpu) -> Self {
        Self {
            gpu,
            started: None,
            waiting: VecDeque::new(),
        }
    }

    pub(super) fn start(&mut self, job: &PictureJob) {
        let is_playing = job.is_playing();
        self.gpu.set_profiling(is_playing);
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

    /// Кадры, о которых видеокарта уже рассказала.
    pub(super) fn finished(&mut self) -> Vec<FrameCost> {
        if self.waiting.is_empty() {
            return Vec::new();
        }
        let mut costs = Vec::new();
        for timing in self.gpu.take_timings() {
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
