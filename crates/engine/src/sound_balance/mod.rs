//! «Сбалансировать звук»: расчёт, который сам ставит громкости.
//!
//! Своего потока у него нет: считает тот, кто позвал, и смотрит за ним через [`Watch`]. Результат — обычные команды монтажа, их видно
//! и можно подвинуть.
mod settings;
mod work;

pub use settings::Settings;
pub use work::{Balanced, Montage, Unbalanced, balance};

use std::sync::{
    Mutex, PoisonError,
    atomic::{AtomicBool, AtomicU32, Ordering},
};

/// Кто смотрит за расчётом: велит остановиться и слушает, сколько сделано. Дорожки меряют в нескольких потоках, и рассказывают они
/// вперемежку.
pub struct Watch<'a> {
    stop: &'a AtomicBool,
    tell: &'a (dyn Fn(f32) + Sync),
    /// Сколько сведений всего монтажа предстоит.
    passes: AtomicU32,
    /// Сколько уже сделано, вместе с начатыми.
    done: Mutex<f32>,
}

impl<'a> Watch<'a> {
    /// `tell` слышит долю сделанного от нуля до единицы.
    pub fn new(stop: &'a AtomicBool, tell: &'a (dyn Fn(f32) + Sync)) -> Self {
        Self {
            stop,
            tell,
            passes: AtomicU32::default(),
            done: Mutex::default(),
        }
    }

    const fn stop_flag(&self) -> &AtomicBool {
        self.stop
    }

    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn expect(&self, passes: usize) {
        let passes = u32::try_from(passes).unwrap_or(u32::MAX);
        self.passes.store(passes, Ordering::Relaxed);
    }

    /// Сведён ещё один кусок размером `share` от всего монтажа.
    fn advance(&self, share: f32) {
        let done = {
            let mut done = self.done.lock().unwrap_or_else(PoisonError::into_inner);
            *done += share;
            *done
        };
        let passes = self.passes.load(Ordering::Relaxed).max(1);
        (self.tell)((done / passes as f32).min(1.0));
    }
}

#[cfg(test)]
mod tests;
