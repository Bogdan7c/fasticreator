//! Как меряют и чем отвечают. Этот файл сборка «до» берёт из нынешнего дерева как есть (`tools/budgets/before.sh`), поэтому звать
//! здесь можно только стандартную библиотеку.
use std::time::{Duration, Instant};

/// Столько процентов лишнего времени добавляют нарочно: так сам инструмент доказывает, что замедление он видит.
const SLOWER: &str = "FASTICREATOR_COST_SLOWER";
/// Какие части мерить, через запятую. Нет — все.
const PARTS: &str = "FASTICREATOR_COST_PARTS";

pub(super) struct Clock {
    extra: f64,
}

impl Clock {
    pub(super) fn from_environment() -> Self {
        let percent = std::env::var(SLOWER).map(|percent| percent.parse::<f64>().unwrap());
        Self {
            extra: percent.unwrap_or_default() / 100.0,
        }
    }

    /// Когда дело кончилось. Нарочно замедленная программа сперва доработает лишнее.
    pub(super) fn since(&self, started: Instant) -> Duration {
        let spent = started.elapsed();
        if self.extra > 0.0 {
            let whole = spent.mul_f64(1.0 + self.extra);
            while started.elapsed() < whole {
                std::hint::spin_loop();
            }
        }
        started.elapsed()
    }

    pub(super) fn timed(&self, times: usize, mut work: impl FnMut(usize)) -> Vec<Duration> {
        let spent = (0..times).map(|number| {
            let started = Instant::now();
            work(number);
            self.since(started)
        });
        spent.collect()
    }
}

pub(super) fn is_asked(part: &str) -> bool {
    std::env::var(PARTS).map_or(true, |parts| parts.split(',').any(|asked| asked == part))
}

/// Ответ замера: одна строка JSON.
pub(super) struct Answer(Vec<String>);

impl Answer {
    pub(super) fn about(project: &str) -> Self {
        let scene = std::path::Path::new(project).file_stem().unwrap();
        Self(vec![format!("\"scene\":{:?}", scene.to_str().unwrap())])
    }

    pub(super) fn number(&mut self, name: &str, value: f64) {
        self.0.push(format!("\"{name}\":{value:.4}"));
    }

    /// Середина и хвосты в миллисекундах: средним заминка прячется.
    pub(super) fn times(&mut self, name: &str, mut times: Vec<Duration>) {
        times.sort_unstable();
        let Some(last) = times.len().checked_sub(1) else {
            return;
        };
        let at = |share: f64| {
            let place = (last as f64 * share).round() as usize;
            times[place].as_secs_f64() * 1e3
        };
        self.0.push(format!(
            "\"{name}\":{{\"p50\":{:.4},\"p95\":{:.4},\"p99\":{:.4},\"max\":{:.4},\"count\":{}}}",
            at(0.5),
            at(0.95),
            at(0.99),
            at(1.0),
            times.len()
        ));
    }

    pub(super) fn print(self) {
        println!("COST {{{}}}", self.0.join(","));
    }
}

/// Сколько памяти занимает процесс, в мегабайтах.
pub(super) fn resident() -> f64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|line| line.starts_with("VmRSS"));
    let kilobytes = line.and_then(|line| line.split_whitespace().nth(1)?.parse::<f64>().ok());
    kilobytes.unwrap_or(f64::NAN) / 1024.0
}
