//! Процессорный эталон наготове: подхватывает звук с того же состояния, на котором опоздала видеокарта.
//!
//! До нужного места он сначала догоняет, и стоит это тем дороже, чем тяжелее граф и длиннее его память. Поэтому эталон
//! знает свою скорость. На весь прогрев времени нет — он проходит только конец: в таком звуке ещё нет хвостов того, что
//! звучало раньше, зато он есть сразу, а точным становится сам, когда эти хвосты всё равно отзвучали бы.
use super::{
    allowance::{Allowance, Need, Stage},
    history::History,
    settings::LivePace,
    walk::raise,
    warmth::Origin,
    workshop::PreparedGraph,
};
use sound::{Block, Machine, Onset, PlayedScore, Timing};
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

/// Всё, из чего эталон восстанавливает своё состояние.
#[derive(Clone, Copy)]
pub(super) struct Past<'a> {
    pub(super) score: &'a PlayedScore,
    pub(super) history: &'a History,
    /// Раньше этого отсчёта входа нет.
    pub(super) earliest: i64,
    /// Столько отсчётов до блока восстанавливают состояние целиком.
    pub(super) depth: i64,
    /// С какого отсчёта точен звук, начатый с этого.
    pub(super) origin: &'a dyn Fn(i64) -> Origin,
}

pub(super) struct Standby {
    machine: Machine,
    /// Отсчёт, с которого продолжает эталон. `None` — его состояние ни к чему не привязано.
    next: Option<i64>,
    /// С этого отсчёта его звук точен.
    exact_from: i64,
    onset: Onset,
    /// Последний посчитанный отсчёт.
    last: Vec<f32>,
    entry: Vec<f32>,
    unheard: Vec<f32>,
    speed: Speed,
}

/// Кусок, которым эталон догоняет нужное место.
const CATCH_UP_BLOCK: u32 = 1024;

impl Deadline<'_> {
    /// Звука ещё не было, и ждут его, а не наоборот. Время вышло — первый кусок всё равно посчитают, хотя бы без прогрева:
    /// тишина после «играть» хуже лишних миллисекунд.
    fn is_before_the_first_sound(self) -> bool {
        matches!(self, Self::Stock { allowance, .. } if allowance.stage() == Stage::Starting)
    }
}

impl Standby {
    /// `None` — эталона у графа нет.
    pub(super) fn new(graph: &PreparedGraph, timing: &Timing, channels: u16) -> Option<Self> {
        let checked = graph.checked().clone();
        let machine = Machine::new(checked, timing.clone(), channels, CATCH_UP_BLOCK).ok()?;
        Some(Self {
            machine,
            next: None,
            exact_from: 0,
            onset: Onset::default(),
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

    /// Считает блок и отвечает, точен ли звук; `None` — не успел. Если эталон стоял в другом месте, сначала догоняет:
    /// дочитывает пропущенное или прогревается заново, смотря что короче.
    pub(super) fn answer(
        &mut self,
        block: &Block,
        past: Past<'_>,
        told: &mut Vec<f32>,
        deadline: Deadline<'_>,
    ) -> Option<bool> {
        let first = block.first_frame;
        // Хотя бы один отсчёт до блока нужен всегда: по нему сшивается стык.
        let from = (first - past.depth.max(1)).max(past.earliest).min(first);
        if self.next.is_none_or(|next| !(from..=first).contains(&next)) {
            self.begin(from, past);
        }
        self.shorten(block, past, deadline);
        while let Some(at) = self.next.filter(|next| *next < first) {
            let left = u32::try_from(first - at).unwrap_or(u32::MAX);
            let part = Block {
                first_frame: at,
                frames: left.min(CATCH_UP_BLOCK),
                ..*block
            };
            let mut unheard = std::mem::take(&mut self.unheard);
            let is_done = self.play(&part, past, &mut unheard, (deadline, Need::CatchUp));
            if is_done {
                self.keep_last(&unheard);
                self.next = Some(part.end());
            }
            self.unheard = unheard;
            if !is_done {
                return None;
            }
            // Первый кусок показал, как быстро идёт счёт.
            self.shorten(block, past, deadline);
        }
        let is_done = self.play(block, past, told, (deadline, Need::KeepGoing));
        self.next = Some(if is_done { block.end() } else { first });
        is_done.then_some(self.exact_from < block.end())
    }

    fn begin(&mut self, from: i64, past: Past<'_>) {
        let origin = (past.origin)(from);
        self.machine.reset();
        self.last.fill(0.0);
        self.next = Some(origin.from);
        self.exact_from = origin.exact_from;
        self.onset = origin.onset;
    }

    /// До блока осталось больше, чем позволяет время: прогрев начинается ближе к нему, и на него уходит только половина
    /// того, что есть. Другая нужна самому блоку и соседям.
    fn shorten(&mut self, block: &Block, past: Past<'_>, deadline: Deadline<'_>) {
        let (Deadline::Stock { allowance, pace }, Some(next)) = (deadline, self.next) else {
            return;
        };
        let left = allowance.left(pace, Need::CatchUp);
        if left.is_zero() && !deadline.is_before_the_first_sound() {
            // Догонять сейчас нельзя вовсе, а пройденное ещё пригодится.
            return;
        }
        // Времени нет, и сколько стоит счёт, уже неважно.
        let unknown = left.is_zero().then_some(f64::INFINITY);
        let Some(load) = self.speed.known().or(unknown) else {
            return;
        };
        let rate = f64::from(block.rate.hertz());
        let affordable = |time: Duration| (time.as_secs_f64() / load.max(1e-9) * rate) as i64;
        let behind = block.first_frame - next;
        // Впереди звук бывает гуще, чем в начале прогрева: четверть времени остаётся на ошибку и на сам блок.
        if behind > affordable(left.mul_f64(0.75)) {
            let nearer = block.first_frame - affordable(left / 2).max(1);
            if nearer > next {
                self.begin(nearer.max(past.earliest).min(block.first_frame), past);
            }
        }
    }

    /// Считает кусок, если на него есть время.
    fn play(
        &mut self,
        block: &Block,
        past: Past<'_>,
        told: &mut Vec<f32>,
        (deadline, need): (Deadline<'_>, Need),
    ) -> bool {
        let length = Duration::from_secs(1) * block.frames / block.rate.hertz();
        if let Deadline::Stock { allowance, pace } = deadline {
            let left = allowance.left(pace, need);
            let is_in_time = self.speed.fits(length, left, pace.waiting_share);
            if !is_in_time && !deadline.is_before_the_first_sound() {
                return false;
            }
        }
        let began = Instant::now();
        past.history.read(block.places(), &mut self.entry);
        let block = &Block {
            onset: self.onset,
            ..*block
        };
        raise(&mut self.entry, block);
        told.clear();
        told.resize(block.samples(), 0.0);
        self.machine.process(block, past.score, &self.entry, told);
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
    /// То же у последнего куска: нот в нём могло быть и больше.
    latest: f64,
    pieces: u32,
}

/// Столько кусков нужно измерить, чтобы судить о скорости. Одному верить нельзя: его могла задержать система.
const ENOUGH_PIECES: u32 = 4;

impl Speed {
    /// Сколько секунд счёта уходит на секунду звука сейчас. `None` — ещё не считали.
    fn known(self) -> Option<f64> {
        (self.pieces > 0).then_some(self.latest)
    }

    fn learn(&mut self, length: Duration, spent: Duration) {
        let load = spent.as_secs_f64() / length.as_secs_f64().max(f64::MIN_POSITIVE);
        self.load = if self.pieces == 0 {
            load
        } else {
            self.load.min(load)
        };
        self.latest = load;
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
