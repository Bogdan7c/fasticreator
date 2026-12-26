//! Вещество: вода, песок и снег — крупинки, дым и огонь — клетки. Где они, знает только видеокарта.
use super::TapePiece;
use super::{GasFlow, GasLook, Moment};
use std::{fmt, ops::Range, sync::Arc};

/// Что показывает клип с веществом.
#[derive(Clone, Debug)]
pub struct MatterContent(pub Arc<dyn MatterSource>);

/// Отвечает, где вещество и как оно выглядит. `None` — его ещё нет или расчёт не вышел.
pub trait MatterSource: Send + Sync + fmt::Debug {
    fn matter_at(&self, at: Moment<'_>) -> Option<Matter>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Matter {
    Grains { flow: MatterFlow, look: MatterLook },
    Gas { flow: GasFlow, look: GasLook },
}

/// Места крупинок до и после показанного момента. В каждом числе две половины — доли сторон сетки, одни единицы — крупинки нет.
#[derive(Clone)]
pub struct MatterFlow {
    /// Запись и номер первой крупинки клипа в ней.
    pub before: (TapePiece, usize),
    pub after: (TapePiece, usize),
    /// Какая доля пути между ними пройдена.
    pub part: f32,
    /// Сколько у клипа крупинок и сколько секунд между записями.
    pub grains: usize,
    pub apart: f32,
    /// Левый верхний угол сетки от середины кадра, её стороны и клетка, в точках проекта.
    pub corner: [f32; 2],
    pub sides: [f32; 2],
    pub cell: f32,
    /// Одинаковые отпечатки — одинаковые места: процессор их не видит.
    pub print: u64,
}

/// Как вещество выглядит. Расчёта эти числа не меняют.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MatterLook {
    pub texture: MatterTexture,
    /// Цвет без умножения на прозрачность, каким он виден на экране.
    pub color: [f32; 4],
    /// Сила блика на краю, доля.
    pub shine: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MatterTexture {
    /// Слитая поверхность. `foam` — насколько белеет то, что быстро летит.
    Smooth { foam: f32 },
    /// Видна каждая крупинка: `size` — во сколько раз она больше своего места, `mottled` — насколько они разные.
    Grainy { size: f32, mottled: f32 },
}

impl MatterFlow {
    /// Крупинки прямо из мест в точках проекта: для проверок, где расчёта нет.
    #[cfg(any(test, feature = "test-support"))]
    pub fn of(
        gpu: &gpu::Gpu,
        places: [&[[f32; 2]]; 2],
        (corner, sides, cell): ([f32; 2], [f32; 2], f32),
    ) -> crate::error::Result<Self> {
        let packed = |places: &[[f32; 2]]| -> crate::error::Result<(TapePiece, usize)> {
            let words = places.iter().map(|place| {
                let share = [0, 1].map(|axis| (place[axis] - corner[axis]) / sides[axis]);
                let [x, y] = share.map(|share| (share * 65534.0).round() as u32);
                x | y << 16
            });
            let words: Vec<u32> = words.collect();
            Ok((
                gpu.create_geometry(&[bytemuck::cast_slice(&words)])?.into(),
                0,
            ))
        };
        Ok(Self {
            before: packed(places[0])?,
            after: packed(places[1])?,
            part: 0.0,
            grains: places[0].len(),
            apart: 1.0 / 60.0,
            corner,
            sides,
            cell,
            print: 0,
        })
    }

    pub(crate) const fn range(&self, (_, first): &(TapePiece, usize)) -> Range<usize> {
        *first..*first + self.grains
    }
}

impl fmt::Debug for MatterFlow {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MatterFlow")
            .field("print", &self.print)
            .field("part", &self.part)
            .field("grains", &self.grains)
            .field("basin", &(self.corner, self.sides, self.cell))
            .finish_non_exhaustive()
    }
}

impl PartialEq for MatterFlow {
    fn eq(&self, other: &Self) -> bool {
        self.print == other.print
            && self.part == other.part
            && self.grains == other.grains
            && (self.corner, self.sides, self.cell) == (other.corner, other.sides, other.cell)
    }
}
