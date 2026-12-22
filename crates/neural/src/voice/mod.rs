//! Очистка голоса от шума: DeepFilterNet3 (Hendrik Schröter, MIT или Apache-2.0).
//!
//! Вся цепочка считается на видеокарте: звук → спектр → признаки → сеть → чистый спектр →
//! звук. Сеть смотрит на 48 000 отсчётов в секунду рядами по 10 мс и отвечает с задержкой в
//! три ряда; задание эту задержку вырезает само.
mod model;
mod signal;

pub use model::VoiceCleaner;

use crate::{
    engine::{Desk, Job, Step},
    error::Result,
    session::{Input, Session},
};
use gpu::{Download, Submission};
use std::{collections::VecDeque, sync::Arc, time::Duration};

/// С какой частотой отсчётов сеть умеет работать.
pub const RATE: u32 = 48_000;
/// Меняется вместе с весами и подготовкой звука: по ней видно, что сохранённый раньше ответ
/// устарел.
pub const VERSION: u32 = 1;
/// Дольше исправная видеокарта один кусок не считает.
const PATIENCE: Duration = Duration::from_secs(20);
/// Полная громкость — единица. Отсчёт громче этого бывает только в испорченном файле.
const LOUDEST: f32 = 64.0;

/// Очистить один канал звука. Ответ той же длины и без сдвига.
pub struct CleanVoice {
    noisy: Arc<[f32]>,
    clean: Vec<f32>,
    /// Сколько отсчётов сеть ещё ответит, прежде чем начнётся сам звук.
    delay_left: usize,
    /// Сколько отсчётов уже отдано сети, вместе с хвостом тишины.
    sent: usize,
    running: Option<Running>,
    /// Куски, которые видеокарта ещё считает.
    pending: VecDeque<(Download, Submission)>,
}

struct Running {
    model: Arc<VoiceCleaner>,
    session: Session,
}

impl CleanVoice {
    pub fn new(noisy: Arc<[f32]>) -> Self {
        Self {
            clean: Vec::with_capacity(noisy.len()),
            noisy,
            delay_left: signal::DELAY,
            sent: 0,
            running: None,
            pending: VecDeque::new(),
        }
    }

    /// Сколько отсчётов надо прогнать, чтобы сеть успела ответить на последний.
    fn total(&self) -> usize {
        self.noisy.len() + signal::DELAY
    }

    /// Забирает самый старый готовый кусок. Задержку сети и лишний хвост отбрасывает сразу:
    /// ответу на часовую запись незачем занимать больше памяти, чем ей самой.
    fn collect(&mut self, desk: &Desk) -> Result<()> {
        let Some((download, submission)) = self.pending.pop_front() else {
            return Ok(());
        };
        let bytes = download.read(desk.gpu(), submission, PATIENCE)?;
        let samples = bytes.as_chunks::<4>().0;
        let late = self.delay_left.min(samples.len());
        self.delay_left -= late;
        let missing = self.noisy.len() - self.clean.len();
        let useful = samples[late..].iter().take(missing);
        self.clean
            .extend(useful.map(|sample| f32::from_le_bytes(*sample)));
        Ok(())
    }

    /// Отсчёты следующего куска; за концом звука — тишина.
    fn next_piece(&self, length: usize) -> Vec<f32> {
        let from = self.sent.min(self.noisy.len());
        let to = (self.sent + length).min(self.noisy.len());
        let mut piece: Vec<f32> = self.noisy[from..to].iter().copied().map(sane).collect();
        piece.resize(length, 0.0);
        piece
    }
}

/// Отсчёт, который можно показать сети. Одно «не число» осталось бы в её памяти и испортило
/// всё до конца звука.
fn sane(sample: f32) -> f32 {
    if sample.is_finite() {
        sample.clamp(-LOUDEST, LOUDEST)
    } else {
        0.0
    }
}

impl Job for CleanVoice {
    type Output = Vec<f32>;

    fn step(&mut self, desk: &Desk) -> Result<Step<Vec<f32>>> {
        // Очередь уже дождалась всех кусков, кроме последнего: чтение здесь не простаивает.
        if self.pending.len() > 1 {
            self.collect(desk)?;
        }
        if self.sent >= self.total() {
            while !self.pending.is_empty() {
                self.collect(desk)?;
            }
            return Ok(Step::Done(std::mem::take(&mut self.clean)));
        }
        let mut running = match self.running.take() {
            Some(running) => running,
            None => {
                let model = desk.model::<VoiceCleaner>(&())?;
                let session = Session::new(desk.gpu(), model.network().clone())?;
                Running { model, session }
            }
        };
        let piece = self.next_piece(running.model.samples_per_run());
        let mut computation = desk.gpu().computation()?;
        let input = (running.model.noisy(), Input::Numbers(&piece));
        running.session.run(&mut computation, &[input])?;
        let result = running.model.clean();
        let download = computation.download(
            running.session.rows(result),
            running.session.row_bytes(result),
        )?;
        let submission = computation.submit()?;
        self.pending.push_back((download, submission));
        self.sent += piece.len();
        self.running = Some(running);
        Ok(Step::Working {
            submission,
            progress: (self.sent as f32 / self.total() as f32).min(1.0),
        })
    }
}
