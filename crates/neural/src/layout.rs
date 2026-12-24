//! Положить картинку иначе: плавно увеличить, подписать место каждой точки, поставить рядом каналы двух картинок.
use crate::{
    error::Result,
    layers::number,
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    picture::Grid,
};

/// Сколько вычислений в группе.
const GROUP: u32 = 64;

/// Числа, которые точка получает за своё место. Первая половина каналов зависит только от столбца, вторая — только
/// от строки, поэтому таблиц две и они маленькие.
pub(crate) struct Axes {
    /// Столбец за столбцом.
    pub(crate) across: Vec<f32>,
    /// Строка за строкой.
    pub(crate) down: Vec<f32>,
}

impl NetworkBuilder<'_> {
    /// Плавно растягивает картинку так, что крайние точки остаются крайними: `align_corners` в PyTorch.
    pub(crate) fn enlarge(
        &mut self,
        label: &str,
        (input, from): (TensorId, Grid),
        to: Grid,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        if shape.places != from.places() || !shape.channels.is_multiple_of(4) || to.places() == 0 {
            return Err(self.error(format!("{label}: {shape:?} на {from:?} до {to:?}")));
        }
        let output = self.tensor(Shape {
            places: to.places(),
            ..shape
        });
        let count = to.places() * shape.channels / 4;
        // Картинка в одну точку тянется как есть.
        let step = |from: u32, to: u32| (from - 1) as f32 / (to - 1).max(1) as f32;
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/picture_enlarge.wgsl"),
            constants: vec![
                ("LANES", number(shape.channels / 4)),
                ("FROM", format!("vec2u({}u, {}u)", from.width, from.height)),
                ("WIDTH", number(to.width)),
                (
                    "STEP",
                    format!(
                        "vec2f({:?}, {:?})",
                        step(from.width, to.width),
                        step(from.height, to.height)
                    ),
                ),
                ("COUNT", number(count)),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Прибавляет каждой точке числа за её место.
    pub(crate) fn add_axes(
        &mut self,
        label: &str,
        (input, grid): (TensorId, Grid),
        axes: &Axes,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let half = shape.channels / 2;
        let fits = shape.places == grid.places()
            && half.is_multiple_of(4)
            && axes.across.len() as u32 == grid.width * half
            && axes.down.len() as u32 == grid.height * half;
        if !fits {
            return Err(self.error(format!(
                "{label}: места не подходят к {shape:?} на {grid:?}"
            )));
        }
        let [across, down] = [&axes.across, &axes.down].map(|table| self.table(table));
        let output = self.tensor(shape);
        self.quads(
            label,
            "source[source_start + index] + select(
                down[index / (2u * HALF) / WIDTH * HALF + index % HALF],
                across[index / (2u * HALF) % WIDTH * HALF + index % HALF],
                index % (2u * HALF) < HALF)",
            vec![("HALF", number(half / 4)), ("WIDTH", number(grid.width))],
            vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("across", Element::Float4, across),
                Binding::constant("down", Element::Float4, down),
            ],
            output,
        );
        Ok(output)
    }

    /// Каналы двух одинаковых картинок подряд: сначала `first`, потом `second`.
    pub(crate) fn beside(
        &mut self,
        label: &str,
        first: TensorId,
        second: TensorId,
    ) -> Result<TensorId> {
        let shape = self.shape(first);
        if self.shape(second) != shape || !shape.channels.is_multiple_of(4) {
            let other = self.shape(second);
            return Err(self.error(format!("{label}: рядом {shape:?} и {other:?}")));
        }
        let output = self.tensor(Shape {
            channels: shape.channels * 2,
            ..shape
        });
        let seen = "index / (2u * LANES) * LANES + index % LANES";
        self.quads(
            label,
            &format!(
                "select(second[second_start + {seen}], first[first_start + {seen}],
                    index % (2u * LANES) < LANES)"
            ),
            vec![("LANES", number(shape.channels / 4))],
            vec![
                Binding::reads("first", Element::Float4, first),
                Binding::reads("second", Element::Float4, second),
            ],
            output,
        );
        Ok(output)
    }
}
