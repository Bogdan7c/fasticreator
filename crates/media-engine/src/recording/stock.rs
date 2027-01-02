//! Запас между микрофоном и диском: сказанное ждёт здесь, пока диск не отвечает.
//!
//! Кладут сюда, никого не дожидаясь. Не поместилось — на этом месте останется тишина той же длины, и сколько её вышло, посчитано.
use crate::error::EngineError;
use std::{
    collections::VecDeque,
    sync::{Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// Кусок записи по порядку.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Block {
    Sound(Vec<f32>),
    /// Столько отсчётов пропало.
    Silence(u64),
}

impl Block {
    pub(super) fn length(&self) -> u64 {
        match self {
            Self::Sound(samples) => samples.len() as u64,
            Self::Silence(length) => *length,
        }
    }

    /// Сколько места он занимает в запасе: тишина ничего не весит.
    pub(super) fn sound(&self) -> usize {
        match self {
            Self::Sound(samples) => samples.len(),
            Self::Silence(_) => 0,
        }
    }
}

/// Что взяли из запаса.
#[derive(Debug, PartialEq)]
pub(super) enum Next {
    Block(Block),
    /// Пока ничего.
    Nothing,
    /// Микрофон закрыт, и всё сказанное взято. Внутри — почему он закрылся раньше просьбы.
    Over(Option<EngineError>),
}

pub(super) struct Stock {
    state: Mutex<State>,
    changed: Condvar,
    /// Сколько отсчётов звука держать самое большее.
    limit: usize,
}

#[derive(Default)]
struct State {
    blocks: VecDeque<Block>,
    /// Сколько звука занято: и того, что ждёт, и того, что пишут прямо сейчас.
    held: usize,
    /// Сколько не поместилось за всю запись.
    spilled: u64,
    /// Сколько прошло всего: и звука, и тишины на месте пропавшего.
    passed: u64,
    is_closed: bool,
    trouble: Option<EngineError>,
}

impl Stock {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            state: Mutex::default(),
            changed: Condvar::new(),
            limit: limit.max(1),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Кладёт звук. Отвечает, сколько первых отсчётов поместилось.
    pub(super) fn put(&self, samples: &[f32]) -> usize {
        let mut state = self.lock();
        let kept = samples.len().min(self.limit.saturating_sub(state.held));
        let (kept_sound, spilled) = samples.split_at(kept);
        if !kept_sound.is_empty() {
            state.held += kept;
            state.blocks.push_back(Block::Sound(kept_sound.to_vec()));
        }
        state.spilled += spilled.len() as u64;
        state.passed += kept as u64;
        state.silence(spilled.len() as u64);
        self.changed.notify_all();
        kept
    }

    /// Кладёт тишину на место пропавшего раньше. Места она не занимает, сколько бы ни длилась.
    pub(super) fn put_silence(&self, length: u64) {
        self.lock().silence(length);
        self.changed.notify_all();
    }

    /// Больше ничего не положат.
    pub(super) fn close(&self, trouble: Option<EngineError>) {
        let mut state = self.lock();
        state.is_closed = true;
        state.trouble = trouble;
        self.changed.notify_all();
    }

    /// Сколько отсчётов не поместилось.
    pub(super) fn spilled(&self) -> u64 {
        self.lock().spilled
    }

    /// Сколько длится запись от первого отсчёта.
    #[cfg(test)]
    pub(super) fn length(&self) -> u64 {
        self.lock().passed
    }

    /// Следующий кусок. Звук из него занимает запас и дальше, пока не скажут [`Stock::is_written`].
    pub(super) fn next(&self, patience: Duration) -> Next {
        let until = Instant::now() + patience;
        let mut state = self.lock();
        loop {
            if let Some(block) = state.blocks.pop_front() {
                return Next::Block(block);
            }
            if state.is_closed {
                return Next::Over(state.trouble.clone());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Next::Nothing;
            }
            let waited = self.changed.wait_timeout(state, left);
            state = waited.unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Столько взятого звука уже в файле: место в запасе свободно.
    pub(super) fn is_written(&self, samples: usize) {
        let mut state = self.lock();
        state.held = state.held.saturating_sub(samples);
    }
}

impl State {
    fn silence(&mut self, length: u64) {
        self.passed += length;
        match self.blocks.back_mut() {
            _ if length == 0 => {}
            // Диск молчит долго: одна длинная тишина, а не тысячи коротких.
            Some(Block::Silence(known)) => *known += length,
            _ => self.blocks.push_back(Block::Silence(length)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AT_ONCE: Duration = Duration::ZERO;

    /// Диск молчит: поместилось, сколько разрешили, остальное стало тишиной той же длины. Освободили место — дальше снова звук, и стоит он на своём месте.
    #[test]
    fn what_does_not_fit_becomes_silence_of_the_same_length() {
        let stock = Stock::new(5);
        assert_eq!(stock.put(&[0.1; 3]), 3);
        assert_eq!(stock.put(&[0.2; 4]), 2);
        assert_eq!(stock.put(&[0.3; 10]), 0);
        stock.put_silence(7);
        assert_eq!(stock.spilled(), 12, "пропавшее раньше считает другой");
        assert_eq!(stock.length(), 3 + 4 + 10 + 7, "место есть у всего");
        let Next::Block(first) = stock.next(AT_ONCE) else {
            panic!("запас пуст");
        };
        assert_eq!(first, Block::Sound(vec![0.1; 3]));
        assert_eq!(stock.put(&[0.4]), 0, "взятое ещё не записано");
        stock.is_written(first.sound());
        assert_eq!(stock.put(&[0.5; 4]), 3);
        stock.close(None);
        let rest = [
            Next::Block(Block::Sound(vec![0.2; 2])),
            Next::Block(Block::Silence(2 + 10 + 7 + 1)),
            Next::Block(Block::Sound(vec![0.5; 3])),
            Next::Block(Block::Silence(1)),
            Next::Over(None),
            Next::Over(None),
        ];
        for next in rest {
            assert_eq!(stock.next(AT_ONCE), next);
        }
    }

    #[test]
    fn waiting_ends_by_itself() {
        let stock = Stock::new(5);
        assert_eq!(stock.next(Duration::from_millis(5)), Next::Nothing);
        let why = EngineError::Microphone("отключён".into());
        stock.close(Some(why.clone()));
        assert_eq!(stock.next(Duration::from_secs(60)), Next::Over(Some(why)));
    }
}
