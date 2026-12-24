//! Внимание по площади кадра. Место смотрит на все места своего окна, а похожесть поправляется на то,
//! насколько они правее и ниже: так сеть чувствует расстояние. Окно во весь кадр — тот же слой.
use crate::{
    error::Result,
    layers::number,
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    transformer::{Attention, HEAD},
};

/// Больше мест по стороне окна не помещается в общую память группы.
const MAX_SIDE: u32 = 64;
/// Запросов в одной группе, как в шейдере.
const QUERIES: u32 = 8;

/// Окно и что сеть о нём знает.
pub(crate) struct Area {
    /// Мест по стороне кадра.
    pub(crate) grid: u32,
    /// Мест по стороне окна.
    pub(crate) side: u32,
    /// По ряду чисел на каждое расстояние по вертикали, от `1 - side` до `side - 1`.
    pub(crate) below: Vec<f32>,
    /// То же по горизонтали.
    pub(crate) aside: Vec<f32>,
    /// Ключ и следом значение места за краем кадра.
    pub(crate) empty: Vec<f32>,
}

impl NetworkBuilder<'_> {
    pub(crate) fn attend_area(
        &mut self,
        label: &str,
        parts: Attention,
        area: &Area,
    ) -> Result<TensorId> {
        let shape = self.shape(parts.queries);
        let Area { grid, side, .. } = *area;
        let distances = ((2 * side).saturating_sub(1) * HEAD) as usize;
        let fits = self.steps() == 1
            && [parts.keys, parts.values].map(|part| self.shape(part)) == [shape; 2]
            && shape.places == grid * grid
            && shape.channels.is_multiple_of(HEAD)
            && (1..=MAX_SIDE).contains(&side)
            && [&area.below, &area.aside]
                .iter()
                .all(|known| known.len() == distances)
            && area.empty.len() == 2 * shape.channels as usize;
        if !fits {
            return Err(self.error(format!(
                "{label}: окно {side} на {grid}, места {shape:?}, расстояний {}",
                area.below.len() / HEAD as usize
            )));
        }
        let heads = shape.channels / HEAD;
        let [below, aside, empty] =
            [&area.below, &area.aside, &area.empty].map(|numbers| self.table(numbers));
        let answer = self.tensor(Shape { ..shape });
        let windows = grid.div_ceil(side).pow(2);
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/attend_area.wgsl"),
            constants: vec![
                ("HEADS", number(heads)),
                ("HEAD", number(HEAD)),
                ("GRID", number(grid)),
                ("SIDE", number(side)),
                ("SCALE", format!("{:?}", 1.0 / (HEAD as f32).sqrt())),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("queries", Element::Float4, parts.queries),
                Binding::reads("keys", Element::Float4, parts.keys),
                Binding::reads("values", Element::Float4, parts.values),
                Binding::constant("below", Element::Float4, below),
                Binding::constant("aside", Element::Float4, aside),
                Binding::constant("empty", Element::Float4, empty),
                Binding::writes("result", answer),
            ],
            groups: heads * windows * (side * side).div_ceil(QUERIES),
        });
        Ok(answer)
    }
}
