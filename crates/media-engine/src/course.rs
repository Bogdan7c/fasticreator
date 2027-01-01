//! Ход замера: на каждом шаге он рассказывает о себе, и там же его задерживают и останавливают.
//!
//! Замер мешает показу тем же, чем и любая работа впрок, поэтому на паузе он стоит. Но мерит он время, и стояние в счёт не идёт: иначе исправный формат вышел бы
//! медленным, а лёгкий файл — тяжёлым.
use crate::error::{EngineError, Result};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

pub(crate) struct Course<'a> {
    cancel: &'a AtomicBool,
    /// Пока он не вернётся, замер стоит.
    progress: &'a mut dyn FnMut(f32),
    steps: usize,
    done: usize,
    /// Сколько замер простоял, пока о нём рассказывали.
    stood: Duration,
}

impl<'a> Course<'a> {
    /// `steps` — сколько шагов впереди: по ним считают долю.
    pub(crate) fn new(
        steps: usize,
        cancel: &'a AtomicBool,
        progress: &'a mut dyn FnMut(f32),
    ) -> Self {
        Self {
            cancel,
            progress,
            steps,
            done: 0,
            stood: Duration::ZERO,
        }
    }

    /// Сделан ещё один шаг.
    pub(crate) fn step(&mut self) -> Result<()> {
        self.done += 1;
        self.is_alive()
    }

    /// Шага ещё нет, но работа идёт: кодер дописывает то, что ему уже отдали.
    pub(crate) fn is_alive(&mut self) -> Result<()> {
        let told = Instant::now();
        (self.progress)((self.done as f32 / self.steps as f32).min(1.0));
        self.stood += told.elapsed();
        if self.cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        Ok(())
    }

    pub(crate) fn watch(&self) -> Stopwatch {
        Stopwatch {
            started: Instant::now(),
            stood: self.stood,
        }
    }
}

/// Сколько замер работал. Отданное видеокарте или кодеру раньше паузы они доделывают и на ней, поэтому первый кадр после неё выходит чуть быстрее, чем есть.
pub(crate) struct Stopwatch {
    started: Instant,
    /// Сколько замер простоял ещё до пуска.
    stood: Duration,
}

impl Stopwatch {
    pub(crate) fn worked(&self, course: &Course<'_>) -> Duration {
        let stood = course.stood.saturating_sub(self.stood);
        self.started.elapsed().saturating_sub(stood)
    }
}
