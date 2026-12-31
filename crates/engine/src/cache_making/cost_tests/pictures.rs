//! Кадры сцены: по одному, вразброс и в темпе показа. Этот файл сборка «до» берёт из нынешнего дерева как есть
//! (`tools/budgets/before.sh`), поэтому звать здесь можно только то, что движок умел уже тогда.
use super::clock::{Answer, Clock};
use media_engine::{
    Gpu,
    playback::{PlaybackPhase, Player},
    render::{FrameRenderer, RenderPace},
    timeline::Timeline,
};
use std::{
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

const FRAMES: usize = 240;
const JUMPS: usize = 40;
/// Столько играют в темпе показа, если монтаж не кончится раньше.
const PLAYED: Duration = Duration::from_secs(6);
/// Первый кадр обязан появиться за это время, иначе замер не вышел.
const PATIENCE: Duration = Duration::from_secs(60);

pub(super) struct Pictures {
    gpu: Gpu,
    timeline: Timeline,
    renderer: FrameRenderer,
    frames: usize,
    /// Кадров, где хоть один слой не нарисовался. Без своего видео сцена легче, и мерили бы уже не её.
    broken: usize,
}

impl Pictures {
    pub(super) fn of(gpu: Gpu, timeline: Timeline) -> Self {
        let frames = timeline.frame_rate.frame_index(timeline.duration).max(1);
        Self {
            renderer: FrameRenderer::new(gpu.clone(), RenderPace::Offline),
            gpu,
            frames: usize::try_from(frames).unwrap(),
            timeline,
            broken: 0,
        }
    }

    /// Сколько кадр готовил процессор и сколько прошло, пока его не дорисовала видеокарта.
    pub(super) fn draw(&mut self, clock: &Clock, frame: usize) -> (Duration, Duration) {
        let frame = (frame % self.frames) as i64;
        let at = self.timeline.frame_rate.frame_start(frame);
        let canvas = self.timeline.canvas;
        let started = Instant::now();
        let drawn = self.renderer.render(&self.timeline, at, canvas).unwrap();
        let prepared = started.elapsed();
        self.broken += usize::from(!drawn.issues.is_empty());
        if let Some(submission) = drawn.submission {
            self.gpu.wait(submission, Duration::from_secs(20)).unwrap();
        }
        (prepared, clock.since(started))
    }

    /// Прогрев: конвейеры собраны, файлы открыты, физика посчитана.
    pub(super) fn warm_up(&mut self, clock: &Clock) {
        for frame in 0..FRAMES.min(self.frames) {
            self.draw(clock, frame);
        }
    }

    /// Кадры подряд, без оглядки на темп показа.
    pub(super) fn one_by_one(&mut self, clock: &Clock, answer: &mut Answer) {
        self.broken = 0;
        let drawn = (0..FRAMES).map(|frame| self.draw(clock, frame));
        let (prepared, whole): (Vec<_>, Vec<_>) = drawn.unzip();
        let lasts = self.timeline.frame_rate.frame_start(1).as_secs_f64();
        let late = whole.iter().filter(|time| time.as_secs_f64() > lasts);
        answer.number("frame_late", late.count() as f64);
        answer.number("frame_broken", self.broken as f64);
        answer.times("frame_cpu", prepared);
        answer.times("frame", whole);
    }

    /// Прыжки: простое число обходит монтаж вразброс и всегда одинаково.
    pub(super) fn jumps(&mut self, clock: &Clock, answer: &mut Answer) {
        let jumps = (0..JUMPS).map(|number| self.draw(clock, number * 7919 % self.frames).1);
        let jumps = jumps.collect();
        answer.times("seek", jumps);
    }

    /// Настоящий проигрыватель, без звука в колонках: сколько стоит кадр и сколько кадров пропало.
    pub(super) fn play(self, answer: &mut Answer) {
        let Self {
            gpu,
            timeline,
            renderer,
            ..
        } = self;
        // Память прежнего рисовальщика досталась бы замеру.
        drop(renderer);
        let canvas = timeline.canvas;
        let ordered = Instant::now();
        let player = Player::new(gpu, Arc::new(timeline), canvas, Arc::new(|| {})).unwrap();
        player.set_muted(true);
        player.play(1.0);
        let (mut costs, mut missed, mut shown) = (Vec::new(), 0, 0);
        let mut first = None;
        loop {
            let status = player.poll();
            if status.frame.is_some() {
                shown += 1;
                first.get_or_insert_with(|| ordered.elapsed());
            }
            costs.extend(status.pace.costs.iter().map(|cost| cost.time));
            missed += status.pace.missed.iter().map(|gap| gap.frames).sum::<u64>();
            let is_over = status.phase == PlaybackPhase::Ended;
            match first {
                Some(first) if is_over || ordered.elapsed() > first + PLAYED => break,
                None => assert!(ordered.elapsed() < PATIENCE, "кадра так и нет"),
                Some(_) => {}
            }
            thread::sleep(Duration::from_millis(1));
        }
        answer.times("play_first", first.into_iter().collect());
        answer.times("play", costs);
        answer.number("play_shown", f64::from(shown));
        answer.number("play_missed", missed as f64);
    }
}
