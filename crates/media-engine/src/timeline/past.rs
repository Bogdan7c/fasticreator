//! Прошлое эффекта с памятью: что ему было дано на каждом шаге расчёта. Само состояние живёт в видеопамяти, у рендера.
use effect_catalog::Settings;
use std::{fmt, sync::Arc};

/// До какого места расчёт дошёл к показанному моменту.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PastClock {
    /// Сколько шагов сделано. Хотя бы один есть всегда.
    pub done: u32,
    /// Какая доля пути до следующего шага пройдена.
    pub part: f32,
}

/// Чем живёт один шаг.
#[derive(Clone, Debug, PartialEq)]
pub struct PastStep {
    pub settings: Settings,
    /// Секунды от начала эффекта; во время разбега — отрицательные.
    pub seconds: f32,
    /// Скорость ветра монтажа и ускорение тяжести, в высотах кадра.
    pub wind: [f32; 2],
    pub gravity: [f32; 2],
}

pub trait PastSource: fmt::Debug + Send + Sync {
    /// Чей это расчёт: у каждого эффекта монтажа номер свой.
    fn owner(&self) -> u64;
    /// Одинаковые отпечатки — одинаковые шаги на всём клипе.
    fn print(&self) -> u64;
    fn clock(&self) -> PastClock;
    /// Шаг `number`, считая с нуля.
    fn step(&self, number: u32) -> PastStep;
}

#[derive(Clone, Debug)]
pub struct Past(pub Arc<dyn PastSource>);

impl PartialEq for Past {
    fn eq(&self, other: &Self) -> bool {
        let marks = |past: &Self| (past.0.owner(), past.0.print(), past.0.clock());
        marks(self) == marks(other)
    }
}

/// Прошлое, в котором ничего не менялось: проба и плитка каталога.
#[derive(Clone, Debug)]
pub struct StillPast {
    pub settings: Settings,
    pub clock: PastClock,
    pub steps_per_second: u32,
    /// Отпечаток выбирает владелец: одинаковым положениям ручек — одинаковый.
    pub print: u64,
}

impl PastSource for StillPast {
    fn owner(&self) -> u64 {
        self.print
    }

    fn print(&self) -> u64 {
        self.print
    }

    fn clock(&self) -> PastClock {
        self.clock
    }

    fn step(&self, number: u32) -> PastStep {
        PastStep {
            settings: self.settings.clone(),
            seconds: (f64::from(number) / f64::from(self.steps_per_second.max(1))) as f32,
            wind: [0.0; 2],
            gravity: Self::GRAVITY,
        }
    }
}

impl StillPast {
    /// Тяжесть, к которой привыкли тела в монтаже: примерно высота кадра за секунду в квадрате.
    const GRAVITY: [f32; 2] = [0.0, 0.926];
}
