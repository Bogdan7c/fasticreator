//! Замер цвета каждой ступени яркости на видеокарте. Что по нему считают дальше, знает
//! [`color::signal`].
use super::{Counted, Pending, ScopePainter, groups, pending::number, shaders::Shaders, words};
use crate::error::Result;
use color::signal::ToneStep;
pub use color::signal::{ToneBand, Tones};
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

/// Читает счётчики, которые заполнил шейдер.
fn tones_from(bytes: &[u8]) -> Tones {
    let read = |place| f64::from(number(bytes, place, u32::from_le_bytes));
    let steps = (0..LEVELS).map(|level| {
        let first = level * NUMBERS;
        ToneStep {
            points: read(first),
            color: [1, 2, 3].map(|channel| read(first + channel) / 255.0),
            tint: read(first + 4) / f64::from(TINT_SCALE),
        }
    });
    Tones::of_steps(steps.collect())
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
            tones_from,
        ))
    }
}
