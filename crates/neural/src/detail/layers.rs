//! Слои сетей, которые увеличивают картинку. Главный — свёртка: на неё уходит почти всё время.
use crate::{
    error::Result,
    kernel::Kernel,
    layers::number,
    network::{Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    picture::Grid,
};

/// Вычислений в группе и сколько выходов по четыре канала она ведёт рядом.
const GROUP: u32 = 64;
const WIDE: u32 = 8;
/// На сколько частей делятся каналы, когда их выравнивают.
const PARTS: u32 = 4;
/// Сколько точек складывает одна группа, когда ищет разброс.
const RUN: u32 = 1024;
/// Добавка к разбросу: с ней сеть учили.
const EPSILON: f32 = 1e-5;

/// Что делается с ответом свёртки.
#[derive(Clone, Copy, Debug)]
pub(super) enum After<'a> {
    AsIs,
    /// Отрицательные числа каждого канала умножаются на свою долю.
    Slopes(&'a [f32]),
    /// Плавный включатель `x · tanh(ln(1 + eˣ))`.
    Mish,
    /// Ответ говорит, какую долю другой картинки оставить.
    ShareOf(TensorId),
    /// Свёртка меняла только первые каналы, остальные берутся со входа.
    KeepRest,
    /// Прибавляется входной кадр: каждый его цвет столько раз подряд, на сколько точек делится одна.
    Frame {
        picture: TensorId,
        points: u32,
    },
}

impl NetworkBuilder<'_> {
    /// Свёртка окном. За краями картинки нули.
    pub(super) fn window(
        &mut self,
        label: &str,
        kernel: &Kernel,
        (input, grid): (TensorId, Grid),
        after: After<'_>,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let keeps = matches!(after, After::KeepRest);
        let channels = if keeps {
            shape.channels
        } else {
            kernel.outputs.next_multiple_of(4)
        };
        let result = Shape {
            places: shape.places,
            channels,
        };
        let fits = shape.places == grid.places()
            && shape.channels.is_multiple_of(4)
            && kernel.side % 2 == 1
            && if keeps {
                kernel.inputs < shape.channels
                    && kernel.inputs == kernel.outputs
                    && kernel.inputs.is_multiple_of(4)
            } else {
                // Кадр лежит четвёрками, а сеть видит в нём три цвета.
                kernel.inputs.next_multiple_of(4) == shape.channels
            }
            && !matches!(after, After::Slopes(slopes) if slopes.len() != kernel.outputs as usize)
            && !matches!(after, After::ShareOf(other) if self.shape(other) != result);
        if !fits {
            return Err(self.error(format!(
                "{label}: картинка {shape:?} на {grid:?}, а веса {}×{}×{}",
                kernel.outputs, kernel.inputs, kernel.side
            )));
        }
        let kernel_quads = kernel.outputs.div_ceil(4);
        let mut bias = kernel.bias.clone();
        bias.resize(channels as usize, 0.0);
        let weight = self.constant(columns(kernel).into());
        let bias = self.table(&bias);
        let output = self.tensor(result);
        let mut bindings = vec![
            Binding::reads("source", Element::Float4, input),
            Binding::constant("weight", Element::Halves8, weight),
            Binding::constant("bias", Element::Float4, bias),
        ];
        let rule = match after {
            After::AsIs => "return sum;".to_owned(),
            After::Slopes(slopes) => {
                let mut slopes = slopes.to_vec();
                slopes.resize(channels as usize, 0.0);
                let slopes = self.table(&slopes);
                bindings.push(Binding::constant("slopes", Element::Float4, slopes));
                "return max(sum, vec4f(0.0)) + slopes[quad] * min(sum, vec4f(0.0));".to_owned()
            }
            // При больших числах экспонента переполняется, а ответ там уже равен самому числу.
            After::Mish => "return sum * tanh(log(1.0 + exp(min(sum, vec4f(30.0)))));".to_owned(),
            After::ShareOf(other) => {
                bindings.push(Binding::reads("other", Element::Float4, other));
                "return other[other_start + place * OUTPUTS + quad] / (1.0 + exp(-sum));".to_owned()
            }
            After::KeepRest => "if quad < SEES { return sum; }
    return source[source_start + place * STRIDE + quad];"
                .to_owned(),
            After::Frame { picture, points } => {
                bindings.push(Binding::reads("frame", Element::Float4, picture));
                format!(
                    "let color = frame[frame_start + place];
    let first = quad * 4u;
    return sum + vec4f(color[min(first / {points}u, 3u)], color[min((first + 1u) / {points}u, 3u)],
        color[min((first + 2u) / {points}u, 3u)], color[min((first + 3u) / {points}u, 3u)]);"
                )
            }
        };
        bindings.push(Binding::writes("result", output));
        let quads = channels / 4;
        let blocks = grid.width.div_ceil(4);
        let across = quads.div_ceil(WIDE);
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/window.wgsl"),
            constants: vec![
                ("WIDTH", number(grid.width)),
                ("HEIGHT", number(grid.height)),
                ("BLOCKS", number(blocks)),
                ("ACROSS", number(across)),
                ("INPUTS", number(kernel.inputs.div_ceil(4))),
                // Сколько четвёрок лежит в одной точке входа.
                ("STRIDE", number(shape.channels / 4)),
                ("OUTPUTS", number(quads)),
                // Сколько четвёрок ответа считает сама свёртка.
                ("SEES", number(kernel_quads)),
                ("SIDE", number(kernel.side)),
                ("REACH", format!("{}i", kernel.side / 2)),
            ],
            helpers: format!(
                "fn finished(sum: vec4f, place: u32, quad: u32) -> vec4f {{ {rule} }}\n"
            ),
            bindings,
            groups: (blocks * grid.height).div_ceil(GROUP / WIDE) * across,
        });
        Ok(output)
    }

    /// Выравнивает четыре части каналов по всей картинке и прибавляет `beside`. В `scale` и `shift` по числу на канал.
    pub(super) fn even_parts(
        &mut self,
        label: &str,
        input: TensorId,
        [scale, shift]: [&[f32]; 2],
        beside: TensorId,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let fits = shape.channels.is_multiple_of(PARTS * 4)
            && scale.len() == shape.channels as usize
            && shift.len() == scale.len()
            && self.shape(beside) == shape
            && shape.width() / 4 <= 65_535 * GROUP;
        if !fits {
            return Err(self.error(format!(
                "{label}: каналов {shape:?}, растяжений {}",
                scale.len()
            )));
        }
        let runs = shape.places.div_ceil(RUN);
        let sums = self.tensor(Shape {
            places: runs * PARTS,
            channels: 2,
        });
        self.operation(Operation {
            label: format!("{label}.spread"),
            body: include_str!("shaders/spread.wgsl"),
            constants: vec![
                ("PLACES", number(shape.places)),
                ("PARTS", number(PARTS)),
                ("QUADS", number(shape.channels / PARTS / 4)),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::writes("result", sums),
            ],
            groups: runs * PARTS,
        });
        let [scale, shift] = [self.table(scale), self.table(shift)];
        let output = self.tensor(shape);
        let count = shape.width() / 4;
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/even.wgsl"),
            constants: vec![
                ("PARTS", number(PARTS)),
                ("RUNS", number(runs)),
                ("CHANNELS", number(shape.channels / 4)),
                ("COUNTED", format!("{:?}", (shape.width() / PARTS) as f32)),
                ("EPSILON", format!("{EPSILON:?}")),
                ("COUNT", number(count)),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::reads("sums", Element::Float2, sums),
                Binding::constant("scale", Element::Float4, scale),
                Binding::constant("shift", Element::Float4, shift),
                Binding::reads("beside", Element::Float4, beside),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Увеличивает картинку в `scale` раз: `offsets` говорит, откуда брать каналы каждой новой точки, `ending`
    /// складывает их в цвет.
    pub(super) fn regrow(
        &mut self,
        label: &str,
        (input, grid): (TensorId, Grid),
        offsets: TensorId,
        ending: &Kernel,
        scale: u32,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let moved = self.shape(offsets);
        let groups = moved.channels / (2 * scale * scale);
        let fits = shape.places == grid.places()
            && moved.places == shape.places
            && groups > 0
            && moved.channels == groups * 2 * scale * scale
            && shape.channels.is_multiple_of(groups * 4)
            && ending.side == 1
            && ending.inputs == shape.channels
            && ending.outputs == 3;
        if !fits {
            return Err(self.error(format!("{label}: картинка {shape:?}, сдвиги {moved:?}")));
        }
        let ending = ending.clone().in_quads();
        // Столбец на входной канал.
        let inputs = ending.inputs as usize;
        let weight: Vec<f32> = (0..inputs)
            .flat_map(|input| (0..4).map(move |output| output * inputs + input))
            .map(|at| ending.weight[at])
            .collect();
        let [weight, bias] = [self.table(&weight), self.table(&ending.bias)];
        let large = grid.enlarged(scale);
        let output = self.tensor(Shape {
            places: large.places(),
            channels: 4,
        });
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/regrow.wgsl"),
            constants: vec![
                ("WIDTH", number(grid.width)),
                ("HEIGHT", number(grid.height)),
                ("SCALE", number(scale)),
                ("GROUPS", number(groups)),
                ("QUADS", number(shape.channels / groups / 4)),
                ("OFFSETS", number(moved.channels)),
                ("COUNT", number(large.places())),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::reads("offsets", Element::Float, offsets),
                Binding::constant("weight", Element::Float4, weight),
                Binding::constant("shift", Element::Float4, bias),
                Binding::writes("result", output),
            ],
            groups: large.places().div_ceil(GROUP),
        });
        Ok(output)
    }
}

/// Веса, как их читает `window.wgsl`: на четыре выхода, четыре входа и точку окна — таблица из четырёх столбцов, столбец
/// на вход. Недостающие входы и выходы — нули.
fn columns(kernel: &Kernel) -> Vec<u8> {
    let window = (kernel.side * kernel.side) as usize;
    let (inputs, outputs) = (kernel.inputs as usize, kernel.outputs as usize);
    let known = |output: usize, input: usize, point: usize| {
        if output < outputs && input < inputs {
            kernel.weight[(output * inputs + input) * window + point]
        } else {
            0.0
        }
    };
    let (rows, lines) = (outputs.div_ceil(4), inputs.div_ceil(4));
    let mut bytes = Vec::with_capacity(rows * lines * window * 32);
    for (row, line) in (0..rows).flat_map(|row| (0..lines).map(move |line| (row, line))) {
        for point in 0..window {
            for (input, output) in
                (0..4).flat_map(|input| (0..4).map(move |output| (input, output)))
            {
                let weight = known(row * 4 + output, line * 4 + input, point);
                bytes.extend(half::f16::from_f32(weight).to_le_bytes());
            }
        }
    }
    bytes
}
