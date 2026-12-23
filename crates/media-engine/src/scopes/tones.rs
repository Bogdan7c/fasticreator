//! Цвет каждой ступени яркости: по нему один кадр подгоняют под другой.
use super::{Counted, Pending, ScopePainter, groups, pending::number, shaders::Shaders, words};
use crate::error::Result;
use gpu::{Dispatch, Purpose, Slice, Texture};

const LEVELS: usize = 256;
/// Точки, три цвета и квадрат цветности.
const NUMBERS: usize = 5;
/// Во сколько раз увеличен квадрат цветности, чтобы стать целым. Он не больше половины, и при самом
/// большом счёте точек сумма ещё входит в 32 бита.
const TINT_SCALE: f32 = 4096.0;
const BYTES: u64 = (LEVELS * NUMBERS * 4) as u64;

/// Те же числа для шейдера.
pub(super) fn wgsl() -> String {
    format!("const TONE_NUMBERS = {NUMBERS}u;\nconst TINT_SCALE = {TINT_SCALE:?};\n")
}

#[derive(Clone, Copy, Debug, Default)]
struct Step {
    points: f64,
    color: [f64; 3],
    /// Сумма квадратов цветности.
    tint: f64,
}

/// Кадр, разложенный по ступеням яркости от чёрного к белому.
#[derive(Clone, Debug)]
pub struct Tones {
    steps: Vec<Step>,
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
    fn from_bytes(bytes: &[u8]) -> Self {
        let read = |place| f64::from(number(bytes, place, u32::from_le_bytes));
        let steps: Vec<Step> = (0..LEVELS)
            .map(|level| {
                let first = level * NUMBERS;
                Step {
                    points: read(first),
                    color: [1, 2, 3].map(|channel| read(first + channel) / 255.0),
                    tint: read(first + 4) / f64::from(TINT_SCALE),
                }
            })
            .collect();
        let points = steps.iter().map(|step| step.points).sum();
        Self { steps, points }
    }

    /// Точки, которые по яркости стоят между долями `from` и `to` всех точек: от 0 до 0,1 — самая
    /// тёмная десятая часть. `None` — в кадре нечего считать.
    pub fn band(&self, from: f32, to: f32) -> Option<ToneBand> {
        let [from, to] = [from, to].map(|share| f64::from(share) * self.points);
        let mut passed = 0.0;
        let mut sum = Step::default();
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
        let [blue, red] = super::chroma(color).map(f64::from);
        let apart = sum.tint / sum.points - blue * blue - red * red;
        Some(ToneBand {
            color,
            spread: apart.max(0.0).sqrt() as f32,
        })
    }
}

impl ScopePainter {
    /// Считает, каким цветом окрашена каждая ступень яркости. Видеокарту не ждёт.
    pub fn tones(&mut self, picture: &Texture) -> Result<Pending<Tones>> {
        let shaders = Shaders::ready(&mut self.shaders, &self.gpu)?;
        let result = self.gpu.create_storage(Purpose::Table, BYTES)?;
        let counted = Counted::of(picture);
        let mut recorder = self.gpu.recorder()?;
        let span = recorder.begin_span("Цвет ступеней яркости");
        recorder.clear_buffer(&result);
        recorder.dispatch(&Dispatch {
            pipeline: &shaders.tones,
            textures: &[picture],
            buffers: &[&result],
            parameters: &words(&[counted.stride]),
            groups: groups(counted.size),
        })?;
        let from = Slice {
            buffer: &result,
            offset: 0,
        };
        let numbers = recorder.download(from, BYTES)?;
        recorder.end_span(span);
        let submission = recorder.submit()?;
        Ok(Pending::new(
            self.gpu.clone(),
            numbers,
            submission,
            Tones::from_bytes,
        ))
    }
}
