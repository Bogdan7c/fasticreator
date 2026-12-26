//! Дым и огонь: посчитанное лежит в видеопамяти, и рисование читает его прямо с ленты.
use super::TapePiece;
use std::{fmt, ops::Range};

/// Газ одного клипа до и после показанного момента.
#[derive(Clone)]
pub struct GasFlow {
    /// Лента и номер первого числа слоя в ней. В числе две соседние клетки, по половине на каждую: корень из густоты, а у
    /// пламени — корни из густоты и жара.
    pub before: (TapePiece, usize),
    pub after: (TapePiece, usize),
    /// Какая доля пути между ними пройдена.
    pub part: f32,
    /// Клеток в ряду и рядов. В ряду их чётное число.
    pub size: [u32; 2],
    /// Левый верхний угол от середины кадра и стороны, в точках проекта.
    pub corner: [f32; 2],
    pub sides: [f32; 2],
    pub burns: bool,
    /// Одинаковые отпечатки — одинаковый дым: процессор его не видит.
    pub print: u64,
}

/// Как дым и пламя выглядят. Расчёта эти числа не меняют.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GasLook {
    /// Цвета без умножения на прозрачность, какими они видны на экране. Прозрачность пламени — его яркость.
    pub smoke: [f32; 4],
    pub flame: [f32; 4],
    /// Насколько дым непрозрачен, единица — обычный.
    pub thickness: f32,
    /// Насколько видны свет и тень, доля.
    pub shading: f32,
}

impl GasFlow {
    /// Дым прямо из густоты и жара каждой клетки: для проверок, где расчёта нет.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(
        gpu: &gpu::Gpu,
        cells: &[[f32; 2]],
        size: [u32; 2],
        (corner, sides): ([f32; 2], [f32; 2]),
        burns: bool,
    ) -> crate::error::Result<Self> {
        let root = |part: f32, most: f32| (part.clamp(0.0, 1.0).sqrt() * most).round() as u32;
        let halves = cells.iter().map(|[soot, heat]| {
            if burns {
                root(soot / 4.0, 255.0) | root(*heat, 255.0) << 8
            } else {
                root(soot / 4.0, 65535.0)
            }
        });
        let halves: Vec<u32> = halves.collect();
        let words = halves.chunks(2).map(|pair| pair[0] | pair[1] << 16);
        let words: Vec<u32> = words.collect();
        let tape = gpu.create_geometry(&[bytemuck::cast_slice(&words)])?;
        Ok(Self {
            before: (tape.clone().into(), 0),
            after: (tape.into(), 0),
            part: 0.0,
            size,
            corner,
            sides,
            burns,
            print: 0,
        })
    }

    pub(crate) const fn range(&self, (_, first): &(TapePiece, usize)) -> Range<usize> {
        *first..*first + (self.size[0] / 2 * self.size[1]) as usize
    }
}

impl fmt::Debug for GasFlow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("GasFlow")
            .field("print", &self.print)
            .field("part", &self.part)
            .field("place", &(self.corner, self.sides, self.size))
            .field("burns", &self.burns)
            .finish_non_exhaustive()
    }
}

impl PartialEq for GasFlow {
    fn eq(&self, other: &Self) -> bool {
        self.print == other.print
            && self.part == other.part
            && self.burns == other.burns
            && (self.corner, self.sides, self.size) == (other.corner, other.sides, other.size)
    }
}
