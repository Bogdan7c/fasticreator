//! Особые слои этой сети. Обычные свёртки лежат в `picture`.
use crate::{
    error::Result,
    layers::number,
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    picture::Grid,
    weights::Weights,
};

/// Вычислений в группе.
const GROUP: u32 = 64;
/// Точек в окне развёртки по каждой оси.
const WINDOW: usize = 4;

/// Всё, что известно о двух кадрах с самого начала.
pub(super) struct Scene {
    pub(super) pictures: [TensorId; 2],
    /// Признаки точек, по четыре числа.
    pub(super) seen: [TensorId; 2],
    pub(super) moment: TensorId,
    pub(super) grid: Grid,
}

/// Ответ блока в его масштабе: поправка к сдвигу, доверие первому кадру и восемь чисел следующему блоку.
#[derive(Clone, Copy)]
pub(super) struct Rough {
    pub(super) answer: TensorId,
    pub(super) grid: Grid,
    /// Во сколько раз картинка блока меньше полной.
    pub(super) scale: u32,
}

/// Что выяснили прошлые блоки.
#[derive(Clone, Copy)]
pub(super) struct Given {
    /// Сдвиг каждой точки полной картинки.
    pub(super) flow: TensorId,
    pub(super) rough: Rough,
}

/// Веса слоя, который увеличивает картинку вдвое окном 4 × 4, а потом, если `shuffle` равен двум, ещё вдвое
/// раскладывает каналы по точкам.
pub(super) struct Unfold {
    inputs: usize,
    /// Каналов у готовой точки.
    channels: usize,
    shuffle: usize,
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Unfold {
    pub(super) fn read(weights: &Weights<'_>, name: &str, shuffle: usize) -> Result<Self> {
        let ([inputs, outputs, tall, wide], weight) =
            weights.floats::<4>(&format!("{name}.weight"))?;
        let (_, bias) = weights.floats::<1>(&format!("{name}.bias"))?;
        let points = shuffle * shuffle;
        let is_known = [tall, wide] == [WINDOW as u32; 2]
            && bias.len() == outputs as usize
            && bias.len().is_multiple_of(points);
        if !is_known {
            return Err(crate::NeuralError::Weights(format!(
                "{name}: веса {inputs}×{outputs}×{tall}×{wide}"
            )));
        }
        Ok(Self {
            inputs: inputs as usize,
            channels: outputs as usize / points,
            shuffle,
            weight,
            bias,
        })
    }

    /// Оставляет только первые каналы ответа.
    pub(super) fn keep(&mut self, channels: usize) {
        let points = self.shuffle * self.shuffle;
        let row = self.channels * points * WINDOW * WINDOW;
        self.channels = self.channels.min(channels);
        let kept = self.channels * points;
        let rows = self.weight.chunks_exact(row);
        self.weight = rows
            .flat_map(|row| &row[..kept * WINDOW * WINDOW])
            .copied()
            .collect();
        self.bias.truncate(kept);
    }

    /// Каналов у точки вместе с пустыми: шейдер пишет четвёрками.
    const fn padded(&self) -> usize {
        self.channels.next_multiple_of(4)
    }

    /// Веса и сдвиги, как их читает `unfold.wgsl`. Ответ чётной точки складывается из точек окна 1 и 3, нечётной
    /// — из 2 и 0, поэтому на ось приходится по две точки, а не по три, как у обычной свёртки.
    fn tables(&self) -> (Vec<f32>, Vec<f32>) {
        const TAPS: [[usize; 2]; 2] = [[1, 3], [2, 0]];
        let (points, padded) = (self.shuffle * self.shuffle, self.padded());
        let raw = self.channels * points;
        let mut weight = Vec::with_capacity(4 * points * padded * 4 * self.inputs);
        for (half, point) in (0..4).flat_map(|half| (0..points).map(move |point| (half, point))) {
            for quad in 0..padded / 4 {
                for tap in 0..4 {
                    let at = TAPS[half / 2][tap / 2] * WINDOW + TAPS[half % 2][tap % 2];
                    for input in 0..self.inputs {
                        weight.extend((0..4).map(|lane| {
                            let channel = quad * 4 + lane;
                            if channel >= self.channels {
                                return 0.0;
                            }
                            let output = channel * points + point;
                            self.weight[(input * raw + output) * WINDOW * WINDOW + at]
                        }));
                    }
                }
            }
        }
        let bias = (0..points).flat_map(|point| {
            (0..padded).map(move |channel| {
                let known = channel < self.channels;
                if known {
                    self.bias[channel * points + point]
                } else {
                    0.0
                }
            })
        });
        (weight, bias.collect())
    }
}

impl NetworkBuilder<'_> {
    /// Увеличивает картинку вдвое или вчетверо.
    pub(super) fn unfold(
        &mut self,
        label: &str,
        unfold: &Unfold,
        (input, grid): (TensorId, Grid),
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let fits = shape.places == grid.places()
            && shape.channels as usize == unfold.inputs
            && shape.channels.is_multiple_of(4);
        if !fits {
            return Err(self.error(format!(
                "{label}: картинка {shape:?} на {grid:?}, а входов {}",
                unfold.inputs
            )));
        }
        let large = grid.enlarged(2 * unfold.shuffle as u32);
        let quads = unfold.padded() as u32 / 4;
        let (weight, bias) = unfold.tables();
        let [weight, bias] = [self.table(&weight), self.table(&bias)];
        let output = self.tensor(Shape {
            places: large.places(),
            channels: quads * 4,
        });
        let count = large.places() * quads;
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/unfold.wgsl"),
            constants: vec![
                ("WIDTH", number(grid.width)),
                ("HEIGHT", number(grid.height)),
                ("SHUFFLE", number(unfold.shuffle as u32)),
                ("INPUTS", number(shape.channels / 4)),
                ("QUADS", number(quads)),
                ("COUNT", number(count)),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("weight", Element::Float4, weight),
                Binding::constant("bias", Element::Float4, bias),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Всё известное в масштабе блока: кадры и признаки, взятые со сдвигом, момент и подсказка прошлого блока.
    /// Первому блоку сдвиг ещё неизвестен.
    pub(super) fn gather(
        &mut self,
        label: &str,
        scene: &Scene,
        known: Option<Given>,
        scale: u32,
    ) -> Result<TensorId> {
        let full = scene.grid;
        let small = full.shrunk(scale);
        let shape = Shape {
            places: full.places(),
            channels: 4,
        };
        let is_whole = [&scene.pictures, &scene.seen]
            .iter()
            .all(|pair| pair.iter().all(|picture| self.shape(*picture) == shape))
            && small.enlarged(scale) == full
            // Подсказку берут посередине между точками прошлого блока: так верно, только если он вдвое мельче.
            && known.is_none_or(|known| known.rough.scale == scale * 2);
        if !is_whole {
            return Err(self.error(format!("{label}: кадр {full:?} не делится на {scale}")));
        }
        let quads = if known.is_some() { 7 } else { 4 };
        let output = self.tensor(Shape {
            places: small.places(),
            channels: quads * 4,
        });
        let [first, second] = scene.pictures;
        let [seen_first, seen_second] = scene.seen;
        let mut bindings = vec![
            Binding::reads("first", Element::Float4, first),
            Binding::reads("second", Element::Float4, second),
            Binding::reads("seen_first", Element::Float4, seen_first),
            Binding::reads("seen_second", Element::Float4, seen_second),
            Binding::reads("moment", Element::Float4, scene.moment),
        ];
        let mut constants = vec![
            ("WIDTH", number(full.width)),
            ("HEIGHT", number(full.height)),
            ("SMALL_WIDTH", number(small.width)),
            ("SCALE", number(scale)),
            ("QUADS", number(quads)),
            ("COUNT", number(small.places())),
        ];
        let mut helpers: String = ["first", "second", "seen_first", "seen_second"]
            .map(taken)
            .concat();
        let body = if let Some(Given { flow, rough }) = known {
            bindings.push(Binding::reads("flow", Element::Float4, flow));
            bindings.push(Binding::reads("rough", Element::Float4, rough.answer));
            constants.extend(rough_constants(rough, self.shape(rough.answer)));
            helpers.push_str(include_str!("shaders/rough.wgsl"));
            helpers.push_str(include_str!("shaders/moved.wgsl"));
            include_str!("shaders/gather.wgsl")
        } else {
            helpers.push_str(include_str!("shaders/still.wgsl"));
            include_str!("shaders/gather.wgsl")
        };
        bindings.push(Binding::writes("result", output));
        self.operation(Operation {
            label: label.to_owned(),
            body,
            constants,
            helpers,
            bindings,
            groups: small.places().div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Прибавляет поправку блока к сдвигу каждой точки полной картинки.
    pub(super) fn refine(
        &mut self,
        label: &str,
        grid: Grid,
        known: Option<Given>,
        rough: Rough,
    ) -> Result<TensorId> {
        let shape = Shape {
            places: grid.places(),
            channels: 4,
        };
        let output = self.tensor(shape);
        let mut bindings = vec![Binding::reads("rough", Element::Float4, rough.answer)];
        let before = known.map_or("vec4f(0.0)", |known| {
            bindings.push(Binding::reads("flow", Element::Float4, known.flow));
            "flow[flow_start + index]"
        });
        bindings.push(Binding::writes("result", output));
        let mut constants = vec![
            ("WIDTH", number(grid.width)),
            ("SCALE", format!("{:?}", rough.scale as f32)),
            ("COUNT", number(grid.places())),
        ];
        constants.extend(rough_constants(rough, self.shape(rough.answer)));
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/refine.wgsl"),
            constants,
            helpers: format!(
                "{}fn before(index: u32) -> vec4f {{ return {before}; }}\n",
                include_str!("shaders/rough.wgsl")
            ),
            bindings,
            groups: grid.places().div_ceil(GROUP),
        });
        Ok(output)
    }
}

fn rough_constants(rough: Rough, shape: Shape) -> [(&'static str, String); 3] {
    [
        ("ROUGH_WIDTH", number(rough.grid.width)),
        ("ROUGH_HEIGHT", number(rough.grid.height)),
        ("ROUGH_QUADS", number(shape.channels / 4)),
    ]
}

/// Функция шейдера: плавно взять точку картинки `name`. За краем тянется крайняя.
fn taken(name: &str) -> String {
    include_str!("shaders/taken.wgsl").replace("PICTURE", name)
}
