//! Процессорный эталон наготове: подхватывает звук с того же состояния, на котором опоздала видеокарта.
//!
//! До нужного места он сначала догоняет, и стоит это тем дороже, чем тяжелее граф и длиннее его память. Поэтому эталон
//! знает свою скорость и считает не дольше, чем ему дали: чего не успел сейчас, досчитает на следующем блоке.
use super::{
    allowance::{Allowance, Need},
    history::History,
    settings::LivePace,
    workshop::PreparedGraph,
};
use sound::{Block, Machine, PlayedScore, Timing};
use std::time::{Duration, Instant};

/// Сколько времени есть у эталона.
#[derive(Clone, Copy)]
pub(super) enum Deadline<'a> {
    /// Файл: сколько понадобится.
    None,
    /// Живой звук: сколько осталось в общем запасе.
    Stock {
        allowance: &'a Allowance,
        pace: &'a LivePace,
    },
}

pub(super) struct Standby {
    machine: Machine,
    /// Отсчёт, с которого продолжает эталон. `None` — его состояние ни к чему не привязано.
    next: Option<i64>,
    /// Сколько отсчётов входа нужно, чтобы состояние стало верным.
    catch_up: u32,
    /// Последний посчитанный отсчёт.
    last: Vec<f32>,
    entry: Vec<f32>,
    unheard: Vec<f32>,
    speed: Speed,
}

/// Кусок, которым эталон догоняет нужное место.
const CATCH_UP_BLOCK: u32 = 1024;

impl Standby {
    /// `None` — эталона у графа нет.
    pub(super) fn new(
        graph: &PreparedGraph,
        timing: &Timing,
        channels: u16,
        catch_up: u32,
    ) -> Option<Self> {
        let checked = graph.checked().clone();
        let machine = Machine::new(checked, timing.clone(), channels, CATCH_UP_BLOCK).ok()?;
        Some(Self {
            machine,
            next: None,
            catch_up,
            last: vec![0.0; usize::from(channels)],
            entry: Vec::new(),
            unheard: Vec::new(),
            speed: Speed::default(),
        })
    }

    pub(super) fn start_over(&mut self) {
        self.next = None;
        self.speed = Speed::default();
    }

    /// Считает блок и отвечает, успел ли. Если эталон стоял в другом месте, сначала догоняет: дочитывает пропущенное
    /// или прогревается заново, смотря что короче.
    pub(super) fn answer(
        &mut self,
        block: &Block,
        score: &PlayedScore,
        history: &History,
        told: &mut Vec<f32>,
        deadline: Deadline<'_>,
    ) -> bool {
        let first = block.first_frame;
        // Хотя бы один отсчёт до блока нужен всегда: по нему сшивается стык.
        let from = first - i64::from(self.catch_up.max(1));
        let from = from.max(history.places().start).min(first);
        let is_near = |next: &i64| (from..=first).contains(next);
        let mut at = match self.next.filter(is_near) {
            Some(next) => next,
            None => {
                self.machine.reset();
                self.last.fill(0.0);
                from
            }
        };
        while at < first {
            let part = Block {
                first_frame: at,
                frames: u32::try_from(first - at)
                    .unwrap_or(u32::MAX)
                    .min(CATCH_UP_BLOCK),
                ..*block
            };
            let mut unheard = std::mem::take(&mut self.unheard);
            let is_done = self.play(
                &part,
                score,
                history,
                &mut unheard,
                (deadline, Need::CatchUp),
            );
            if is_done {
                self.keep_last(&unheard);
                at = part.end();
            }
            self.unheard = unheard;
            if !is_done {
                self.next = Some(at);
                return false;
            }
        }
        let is_done = self.play(block, score, history, told, (deadline, Need::KeepGoing));
        self.next = Some(if is_done { block.end() } else { first });
        is_done
    }

    /// Считает кусок, если на него есть время.
    fn play(
        &mut self,
        block: &Block,
        score: &PlayedScore,
        history: &History,
        told: &mut Vec<f32>,
        (deadline, need): (Deadline<'_>, Need),
    ) -> bool {
        let length = Duration::from_secs(1) * block.frames / block.rate.hertz();
        if let Deadline::Stock { allowance, pace } = deadline {
            let left = allowance.left(pace, need);
            if !self.speed.fits(length, left, pace.waiting_share) {
                return false;
            }
        }
        let began = Instant::now();
        history.read(block.places(), &mut self.entry);
        told.clear();
        told.resize(block.samples(), 0.0);
        self.machine.process(block, score, &self.entry, told);
        if let Deadline::Stock { allowance, pace } = deadline {
            let spent = began.elapsed();
            allowance.spend(pace, spent);
            self.speed.learn(length, spent);
        }
        true
    }

    /// Что эталон отдал бы на отсчёте прямо перед последним блоком, если он к нему догонял.
    pub(super) fn before(&self) -> &[f32] {
        &self.last
    }

    /// Запоминает конец отданного блока: со следующего он продолжит.
    pub(super) fn keep_last(&mut self, told: &[f32]) {
        let end = told.len() - self.last.len();
        self.last.copy_from_slice(&told[end..]);
    }
}

/// С какой скоростью процессор считает этот граф. Берётся лучший кусок: заминка системы графа не порочит.
#[derive(Clone, Copy, Debug, Default)]
struct Speed {
    /// Сколько секунд счёта уходит на секунду звука.
    load: f64,
    pieces: u32,
}

/// Столько кусков нужно измерить, чтобы судить о скорости. Одному верить нельзя: его могла задержать система.
const ENOUGH_PIECES: u32 = 4;

impl Speed {
    fn learn(&mut self, length: Duration, spent: Duration) {
        let load = spent.as_secs_f64() / length.as_secs_f64().max(f64::MIN_POSITIVE);
        self.load = if self.pieces == 0 {
            load
        } else {
            self.load.min(load)
        };
        self.pieces = self.pieces.saturating_add(1);
    }

    /// Успеет ли эталон посчитать `length` звука за `left`. `share` — доля сыгранного, которую эталонам возвращают:
    /// граф тяжелее неё процессор не догонит никогда, и пробовать незачем.
    fn fits(self, length: Duration, left: Duration, share: f32) -> bool {
        let is_hopeless = self.pieces >= ENOUGH_PIECES && self.load >= f64::from(share);
        let expected = length.as_secs_f64() * self.load;
        !is_hopeless && !left.is_zero() && expected <= left.as_secs_f64()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_graph_too_heavy_for_the_processor_is_given_up_and_a_hiccup_is_not() {
        const LENGTH: Duration = Duration::from_millis(20);
        let (plenty, share) = (Duration::from_secs(1), 0.5);
        let mut speed = Speed::default();
        assert!(
            speed.fits(LENGTH, plenty, share),
            "о новом графе ничего не известно"
        );
        assert!(!speed.fits(LENGTH, Duration::ZERO, share));
        for _ in 0..3 {
            speed.learn(LENGTH, Duration::from_millis(100));
            assert!(speed.fits(LENGTH, plenty, share));
        }
        speed.learn(LENGTH, Duration::from_millis(12));
        assert!(
            !speed.fits(LENGTH, plenty, share),
            "медленнее, чем возвращают"
        );
        speed.learn(LENGTH, Duration::from_millis(2));
        assert!(
            speed.fits(LENGTH, plenty, share),
            "мешала система, а не граф"
        );
        assert!(!speed.fits(LENGTH, Duration::from_millis(1), share));
    }
}
