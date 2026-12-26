//! Круги на воде: посчитанные высоты лежат в видеопамяти, и рисование читает их прямо с ленты.
use super::TapePiece;
use std::{fmt, ops::Range, sync::Arc};

/// Вода одного эффекта до и после показанного момента.
#[derive(Clone)]
pub struct WaveFlow {
    /// Лента и номер первого числа слоя в ней. В числе две соседние клетки, по половине на каждую: пятнадцать бит высоты со
    /// знаком, а старший бит — стоит ли там предмет.
    pub before: (TapePiece, usize),
    pub after: (TapePiece, usize),
    /// Какая доля пути между ними пройдена.
    pub part: f32,
    /// Клеток в ряду и рядов. В ряду их чётное число.
    pub size: [u32; 2],
    /// Сторона клетки в тех же единицах, в которых записана высота.
    pub cell: f32,
    /// Левый верхний угол от середины кадра и стороны, в точках проекта.
    pub corner: [f32; 2],
    pub sides: [f32; 2],
    /// Одинаковые отпечатки — одинаковая вода: процессор её не видит.
    pub print: u64,
}

/// Откуда рисование берёт воду. Спросить её может только оно: ответ ждут, пока мир не дойдёт до этого места, а перебирать
/// эффекты приходится и тем, кому ждать нельзя.
pub trait WaveSource: fmt::Debug + Send + Sync {
    /// `None` — воды ещё нет, и картинка гладкая.
    fn flow(&self) -> Option<WaveFlow>;
}

#[derive(Clone, Debug)]
pub struct Waves(pub Arc<dyn WaveSource>);

impl PartialEq for Waves {
    /// Сами высоты процессору не видны, а ждать их ради сравнения нельзя.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Как рябь выглядит. Расчёта эти числа не меняют.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaveLook {
    /// На сколько точек проекта пологая волна сдвигает картинку, в пересчёте на склон в единицу. Крутая сдвигает меньше.
    pub bends: f32,
    /// Сила бликов: единица — обычные.
    pub shine: f32,
    /// Какая доля эффекта видна поверх картинки до него.
    pub mix: f64,
}

impl WaveFlow {
    /// Вода прямо из высот и берегов: для проверок, где расчёта нет.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(
        gpu: &gpu::Gpu,
        cells: &[(f32, bool)],
        (size, cell): ([u32; 2], f32),
        (corner, sides): ([f32; 2], [f32; 2]),
    ) -> crate::error::Result<Self> {
        let halves = cells.iter().map(|(height, is_banked)| {
            let steps = (height / 2.0).clamp(-1.0, 1.0) * 16383.0;
            (steps.round() as i16 as u16 & 0x7fff) | u16::from(*is_banked) << 15
        });
        let halves: Vec<u16> = halves.collect();
        let tape = gpu.create_geometry(&[bytemuck::cast_slice(&halves)])?;
        Ok(Self {
            before: (tape.clone().into(), 0),
            after: (tape.into(), 0),
            part: 0.0,
            size,
            cell,
            corner,
            sides,
            print: 0,
        })
    }

    pub(crate) const fn range(&self, (_, first): &(TapePiece, usize)) -> Range<usize> {
        *first..*first + (self.size[0] / 2 * self.size[1]) as usize
    }

    /// Всё, что отличает одну воду от другой.
    fn marks(&self) -> (u64, f32, [u32; 2], [f32; 2], [f32; 2]) {
        (self.print, self.part, self.size, self.corner, self.sides)
    }
}

impl fmt::Debug for WaveFlow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("WaveFlow")
            .field(&self.marks())
            .finish()
    }
}

impl PartialEq for WaveFlow {
    fn eq(&self, other: &Self) -> bool {
        self.marks() == other.marks()
    }
}
