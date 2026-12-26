//! Кадр, разложенный по ступеням яркости: по нему один кадр подгоняют под другой.
use super::chroma;

/// Всё, что попало на одну ступень яркости. Складывает это тот, кто видел кадр.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ToneStep {
    /// Сколько точек.
    pub points: f64,
    /// Сумма их цветов.
    pub color: [f64; 3],
    /// Сумма квадратов их цветности.
    pub tint: f64,
}

/// Ступени от чёрного к белому.
#[derive(Clone, Debug)]
pub struct Tones {
    steps: Vec<ToneStep>,
    points: f64,
}

/// Часть точек кадра, соседних по яркости.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneBand {
    /// Средний цвет сигнала.
    pub color: [f32; 3],
    /// Насколько цвета расходятся вокруг среднего: стандартное отклонение цветности.
    pub spread: f32,
}

impl Tones {
    /// `steps` — от самой тёмной ступени к самой светлой.
    pub fn of_steps(steps: Vec<ToneStep>) -> Self {
        let points = steps.iter().map(|step| step.points).sum();
        Self { steps, points }
    }

    /// Точки, которые по яркости стоят между долями `from` и `to` всех точек: от 0 до 0,1 — самая
    /// тёмная десятая часть. `None` — в кадре нечего считать.
    pub fn band(&self, from: f32, to: f32) -> Option<ToneBand> {
        let [from, to] = [from, to].map(|share| f64::from(share) * self.points);
        let mut passed = 0.0;
        let mut sum = ToneStep::default();
        for step in self.steps.iter().filter(|step| step.points > 0.0) {
            let inside = (to.min(passed + step.points) - from.max(passed)).max(0.0);
            passed += step.points;
            let share = inside / step.points;
            sum.points += inside;
            sum.tint += step.tint * share;
            for (whole, part) in sum.color.iter_mut().zip(step.color) {
                *whole += part * share;
            }
        }
        if sum.points <= 0.0 {
            return None;
        }
        let color = sum.color.map(|channel| (channel / sum.points) as f32);
        let [blue, red] = chroma(color).map(f64::from);
        let apart = sum.tint / sum.points - blue * blue - red * red;
        Some(ToneBand {
            color,
            spread: apart.max(0.0).sqrt() as f32,
        })
    }
}
