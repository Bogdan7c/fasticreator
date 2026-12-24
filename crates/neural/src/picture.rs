//! Слои картинки. Картинка лежит в одном ряду: места — её точки строка за строкой, у каждой
//! каналы подряд. Каналы идут четвёрками, поэтому их число кратно четырём.
use crate::{
    error::Result,
    kernel::Kernel,
    layers::{Activation, number},
    network::{Binding, ConstantId, Element, NetworkBuilder, Operation, Shape, TensorId},
};

/// Сколько вычислений в группе.
const GROUP: u32 = 64;
/// Сколько точек складывает одна группа, когда ищет среднее.
const RUN: u32 = 1024;

/// Размер картинки в точках.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Grid {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl Grid {
    pub(crate) const fn square(side: u32) -> Self {
        Self {
            width: side,
            height: side,
        }
    }

    pub(crate) const fn places(self) -> u32 {
        self.width * self.height
    }

    pub(crate) const fn halved(self) -> Self {
        Self {
            width: self.width.div_ceil(2),
            height: self.height.div_ceil(2),
        }
    }

    /// Сколько плиток со стороной `side` ложится в картинку.
    pub(crate) const fn shrunk(self, side: u32) -> Self {
        Self {
            width: self.width / side,
            height: self.height / side,
        }
    }

    pub(crate) const fn doubled(self) -> Self {
        self.enlarged(2)
    }

    /// Каждая точка становится квадратом со стороной `side`.
    pub(crate) const fn enlarged(self, side: u32) -> Self {
        Self {
            width: self.width * side,
            height: self.height * side,
        }
    }
}

/// Размер ответа свёртки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pace {
    /// Точек столько же.
    Every,
    /// Каждая вторая: картинка вдвое меньше.
    Second,
    /// Картинка режется на плитки размером с окно, каждая становится одной точкой.
    Tile,
}

/// Что видно за краем картинки.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Beyond {
    Zeros,
    /// Крайняя точка тянется дальше.
    Edge,
}

/// Как свёртка читает вход и что делает с ответом.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lens {
    pub(crate) pace: Pace,
    pub(crate) beyond: Beyond,
    /// Сторона квадрата новых точек, который сложен в одной точке входа наборами каналов: свёртка сразу
    /// видит картинку во столько раз большей. Единица — картинка лежит как есть.
    pub(crate) packed: u32,
    /// Меняет вход до свёртки.
    pub(crate) before: Activation,
    pub(crate) after: Activation,
    /// Складывается с ответом.
    pub(crate) beside: Option<TensorId>,
}

impl Lens {
    /// Обычная свёртка: за краями нули, вход как есть.
    pub(crate) const fn plain(pace: Pace, after: Activation) -> Self {
        Self {
            pace,
            beyond: Beyond::Zeros,
            packed: 1,
            before: Activation::Keep,
            after,
            beside: None,
        }
    }
}

/// Место точки двумя числами: у первой точки и на сколько меняется к следующей.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slopes {
    pub(crate) across: [f32; 2],
    pub(crate) down: [f32; 2],
}

impl NetworkBuilder<'_> {
    /// Свёртка окном `kernel.side`. Каждый выход видит либо все каналы, либо только свой.
    /// За краями картинки — нули.
    pub(crate) fn picture_conv(
        &mut self,
        name: &str,
        kernel: &Kernel,
        input: (TensorId, Grid),
        pace: Pace,
        activation: Activation,
    ) -> Result<TensorId> {
        self.picture_conv_by(name, kernel, input, Lens::plain(pace, activation))
    }

    /// То же, но о входе и ответе сказано всё.
    pub(crate) fn picture_conv_by(
        &mut self,
        name: &str,
        kernel: &Kernel,
        (input, stored): (TensorId, Grid),
        lens: Lens,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        // Какой картинку видит окно.
        let grid = stored.enlarged(lens.packed);
        let channels = shape.channels / (lens.packed * lens.packed);
        let outputs = kernel.outputs;
        let is_own = kernel.inputs == 1 && outputs == channels;
        // Маска — картинка с одним каналом: её точки читаются по одной.
        let is_single = channels == 1;
        let sees_all = kernel.inputs == channels || kernel.inputs + 1 == channels;
        let is_tiled = lens.pace == Pace::Tile;
        let (after, stride) = match lens.pace {
            Pace::Every => (grid, 1),
            Pace::Second => (grid.halved(), 2),
            Pace::Tile => (grid.shrunk(kernel.side), kernel.side),
        };
        let result = Shape {
            places: after.places(),
            channels: outputs,
        };
        let fits = shape.places == stored.places()
            && outputs.is_multiple_of(4)
            && (is_tiled || kernel.side % 2 == 1)
            && (is_single || channels.is_multiple_of(4))
            && channels * lens.packed * lens.packed == shape.channels
            && !(is_single && lens.packed > 1)
            && (is_own || sees_all)
            && lens
                .beside
                .is_none_or(|beside| self.shape(beside) == result);
        if !fits {
            return Err(self.error(format!(
                "{name}: картинка {shape:?} на {stored:?}, а веса {outputs}×{}×{}",
                kernel.inputs, kernel.side
            )));
        }
        let (body, weight) = if is_own {
            (include_str!("shaders/picture_own.wgsl"), own_quads(kernel))
        } else {
            let body = include_str!("shaders/picture_conv.wgsl");
            (body, all_quads(kernel))
        };
        let weight = self.table(&weight);
        let bias = self.table(&kernel.bias);
        let output = self.tensor(result);
        let count = after.places() * outputs / 4;
        let (element, rule) = if is_single {
            (
                Element::Float,
                "return vec4f(source[source_start + place], 0.0, 0.0, 0.0);",
            )
        } else if lens.packed > 1 {
            // Наборы каналов идут по строкам: левый верхний, правый верхний и так далее.
            let rule = "let at = vec2u(place % WIDTH, place / WIDTH);
                let part = at.y % PACKED * PACKED + at.x % PACKED;
                let small = at.y / PACKED * (WIDTH / PACKED) + at.x / PACKED;
                return source[source_start + (small * PACKED * PACKED + part) * INPUTS + quad];";
            (Element::Float4, rule)
        } else {
            let rule = "return source[source_start + place * INPUTS + quad];";
            (Element::Float4, rule)
        };
        let before = match lens.before {
            Activation::Keep => "seen(place, quad)",
            Activation::Relu => "max(seen(place, quad), vec4f(0.0))",
            other => return Err(self.error(format!("{name}: до свёртки не бывает {other:?}"))),
        };
        let mut bindings = vec![
            Binding::reads("source", element, input),
            Binding::constant("weight", Element::Float4, weight),
            Binding::constant("bias", Element::Float4, bias),
        ];
        let beside = lens.beside.map_or("vec4f(0.0)", |beside| {
            bindings.push(Binding::reads("beside", Element::Float4, beside));
            "beside[beside_start + index]"
        });
        bindings.push(Binding::writes("result", output));
        self.operation(Operation {
            label: name.to_owned(),
            body,
            constants: vec![
                ("WIDTH", number(grid.width)),
                ("HEIGHT", number(grid.height)),
                ("RESULT_WIDTH", number(after.width)),
                ("PACKED", number(lens.packed)),
                ("INPUTS", number(channels.div_ceil(4))),
                ("OUTPUTS", number(outputs / 4)),
                ("SIDE", number(kernel.side)),
                ("STRIDE", number(stride)),
                // На сколько точек окно начинается раньше своей.
                ("REACH", number(if is_tiled { 0 } else { kernel.side / 2 })),
                ("EXTENDS", (lens.beyond == Beyond::Edge).to_string()),
                ("COUNT", number(count)),
            ],
            helpers: format!(
                "{}fn seen(place: u32, quad: u32) -> vec4f {{ {rule} }}
fn input(place: u32, quad: u32) -> vec4f {{ return {before}; }}
fn known(index: u32) -> vec4f {{ return {beside}; }}\n",
                lens.after.wgsl()
            ),
            bindings,
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Каналы каждой точки умножаются на одну и ту же таблицу.
    pub(crate) fn dense_kernel(
        &mut self,
        name: &str,
        kernel: &Kernel,
        input: TensorId,
        activation: Activation,
    ) -> Result<TensorId> {
        if kernel.side != 1 {
            return Err(self.error(format!("{name}: окно {0}×{0}, а не точка", kernel.side)));
        }
        let weight = self.constant(kernel.halves().into());
        let bias = self.table(&kernel.bias);
        let sizes = [kernel.outputs, kernel.inputs];
        self.dense_by(name, input, (weight, sizes), bias, activation)
    }

    /// Увеличивает картинку вдвое и складывает с той, что уже такого размера.
    ///
    /// `packed` — либо обычная картинка, и точка повторяется четырежды, либо у каждой точки
    /// вчетверо больше каналов: по набору на каждую из четырёх новых.
    pub(crate) fn double(
        &mut self,
        label: &str,
        (packed, grid): (TensorId, Grid),
        beside: TensorId,
        activation: Activation,
    ) -> Result<TensorId> {
        let shape = self.shape(beside);
        let given = self.shape(packed);
        let is_packed = given.channels == shape.channels * 4;
        let fits = shape.places == grid.doubled().places()
            && given.places == grid.places()
            && (is_packed || given.channels == shape.channels)
            && shape.channels.is_multiple_of(4);
        if !fits {
            return Err(self.error(format!("{label}: {given:?} не ложится на {shape:?}")));
        }
        let output = self.tensor(shape);
        let count = shape.width() / 4;
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/picture_double.wgsl"),
            constants: vec![
                ("WIDTH", number(grid.width)),
                ("CHANNELS", number(shape.channels / 4)),
                ("PACKED", number(given.channels / 4)),
                ("IS_PACKED", is_packed.to_string()),
                ("COUNT", number(count)),
            ],
            helpers: activation.wgsl(),
            bindings: vec![
                Binding::reads("source", Element::Float4, packed),
                Binding::reads("beside", Element::Float4, beside),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Каждый канал умножается на свою долю, а доли зависят от среднего по всей картинке.
    pub(crate) fn weigh_channels(
        &mut self,
        name: &str,
        [narrow, wide]: [&Kernel; 2],
        input: TensorId,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let parts = self.sum_runs(&format!("{name}.parts"), input, 1.0);
        let share = 1.0 / shape.places as f32;
        let whole = self.sum_runs(&format!("{name}.mean"), parts, share);
        if self.shape(whole).places != 1 {
            return Err(self.error(format!("{name}: картинка {shape:?} слишком велика")));
        }
        let near = self.dense_kernel(&format!("{name}.narrow"), narrow, whole, Activation::Relu)?;
        let shares = self.dense_kernel(&format!("{name}.wide"), wide, near, Activation::Sigmoid)?;
        let output = self.tensor(shape);
        let count = shape.width() / 4;
        self.operation(Operation {
            label: name.to_owned(),
            body: include_str!("shaders/picture_weigh.wgsl"),
            constants: vec![
                ("CHANNELS", number(shape.channels / 4)),
                ("COUNT", number(count)),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::reads("shares", Element::Float4, shares),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Складывает каждые [`RUN`] точек подряд и умножает сумму на `scale`.
    fn sum_runs(&mut self, label: &str, input: TensorId, scale: f32) -> TensorId {
        let shape = self.shape(input);
        let after = Shape {
            places: shape.places.div_ceil(RUN),
            channels: shape.channels,
        };
        let output = self.tensor(after);
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/picture_sum.wgsl"),
            constants: vec![
                ("PLACES", number(shape.places)),
                ("CHANNELS", number(shape.channels / 4)),
                ("SHARE", number(RUN / GROUP)),
                ("SCALE", format!("{scale:?}")),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::writes("result", output),
            ],
            groups: after.width() / 4,
        });
        output
    }

    /// Прибавляет таблицу: одну на все места или свою каждому месту.
    pub(crate) fn add_table(
        &mut self,
        label: &str,
        input: TensorId,
        numbers: &[f32],
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let count = numbers.len() as u32;
        if (count != shape.channels && count != shape.width()) || !count.is_multiple_of(4) {
            return Err(self.error(format!("{label}: чисел {count}, а мест {shape:?}")));
        }
        let known = self.table(numbers);
        let output = self.tensor(shape);
        self.quads(
            label,
            "source[source_start + index] + known[index % KNOWN]",
            vec![("KNOWN", number(count / 4))],
            vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("known", Element::Float4, known),
            ],
            output,
        );
        Ok(output)
    }

    /// То же, но у таблицы мест больше, чем у входа: лишние встают после него.
    pub(crate) fn append_table(
        &mut self,
        label: &str,
        input: TensorId,
        numbers: &[f32],
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let count = numbers.len() as u32;
        let fits = count > shape.width()
            && count.is_multiple_of(shape.channels)
            && shape.channels.is_multiple_of(4)
            && self.steps() == 1;
        if !fits {
            return Err(self.error(format!("{label}: чисел {count}, а мест {shape:?}")));
        }
        let known = self.table(numbers);
        let output = self.tensor(Shape {
            places: count / shape.channels,
            ..shape
        });
        self.quads(
            label,
            "known[index]
                + source[source_start + min(index, OWN - 1u)] * f32(index < OWN)",
            vec![("OWN", number(shape.width() / 4))],
            vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("known", Element::Float4, known),
            ],
            output,
        );
        Ok(output)
    }

    /// Прибавляет слой, которому показали только место точки. Таблица такого слоя весила бы
    /// больше всей сети, поэтому место считает сам шейдер.
    pub(crate) fn add_slopes(
        &mut self,
        label: &str,
        input: TensorId,
        grid: Grid,
        slopes: Slopes,
        kernel: &Kernel,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let fits = kernel.inputs == 2
            && kernel.side == 1
            && kernel.outputs == shape.channels
            && shape.channels.is_multiple_of(4)
            && shape.places == grid.places();
        if !fits {
            return Err(self.error(format!(
                "{label}: картинка {shape:?} на {grid:?}, а веса {}×{}",
                kernel.outputs, kernel.inputs
            )));
        }
        // Четвёрка выходов: их доли вдоль, поперёк и сдвиги.
        let mut table: Vec<f32> = Vec::with_capacity(kernel.outputs as usize * 3);
        let quads = kernel
            .weight
            .as_chunks::<8>()
            .0
            .iter()
            .zip(kernel.bias.as_chunks::<4>().0);
        for (weight, bias) in quads {
            table.extend(weight.iter().step_by(2));
            table.extend(weight.iter().skip(1).step_by(2));
            table.extend(bias);
        }
        let table = self.table(&table);
        let output = self.tensor(shape);
        let count = shape.width() / 4;
        let pair = |numbers: [f32; 2]| format!("vec2f({:?}, {:?})", numbers[0], numbers[1]);
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/picture_slopes.wgsl"),
            constants: vec![
                ("WIDTH", number(grid.width)),
                ("CHANNELS", number(shape.channels / 4)),
                ("ORIGIN", pair([slopes.across[0], slopes.down[0]])),
                ("STEP", pair([slopes.across[1], slopes.down[1]])),
                ("COUNT", number(count)),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("slopes", Element::Float4, table),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Неизменные числа, с которых сеть начинает.
    pub(crate) fn begin_with(&mut self, label: &str, known: ConstantId, shape: Shape) -> TensorId {
        let output = self.tensor(shape);
        let bindings = vec![Binding::constant("known", Element::Float4, known)];
        self.quads(label, "known[index]", Vec::new(), bindings, output);
        output
    }

    /// Несколько мест подряд, начиная с `first`.
    pub(crate) fn take(
        &mut self,
        label: &str,
        input: TensorId,
        first: u32,
        places: u32,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        if first + places > shape.places || !shape.channels.is_multiple_of(4) {
            return Err(self.error(format!("{label}: нет мест {first}+{places} в {shape:?}")));
        }
        let output = self.tensor(Shape { places, ..shape });
        self.quads(
            label,
            "source[source_start + FIRST + index]",
            vec![("FIRST", number(first * shape.channels / 4))],
            vec![Binding::reads("source", Element::Float4, input)],
            output,
        );
        Ok(output)
    }

    /// Простая операция над четвёрками: `rule` — выражение WGSL от номера четвёрки `index`.
    pub(crate) fn quads(
        &mut self,
        label: &str,
        rule: &str,
        mut constants: Vec<(&'static str, String)>,
        mut bindings: Vec<Binding>,
        output: TensorId,
    ) {
        let count = self.steps() * self.shape(output).width() / 4;
        constants.push(("COUNT", number(count)));
        bindings.push(Binding::writes("result", output));
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/quads.wgsl"),
            constants,
            helpers: format!("fn quad(index: u32) -> vec4f {{ return {rule}; }}\n"),
            bindings,
            groups: count.div_ceil(GROUP),
        });
    }
}

/// Веса так, как их читает `picture_conv.wgsl`: четвёрка выходов, точка окна, четвёрка входов,
/// вход, выход. Недостающие входы получают нули.
pub(crate) fn all_quads(kernel: &Kernel) -> Vec<f32> {
    let [inputs, window] = [kernel.inputs as usize, (kernel.side * kernel.side) as usize];
    let padded = inputs.next_multiple_of(4);
    let mut quads = vec![0.0; kernel.outputs as usize * padded * window];
    for (index, weight) in kernel.weight.iter().enumerate() {
        let point = index % window;
        let input = index / window % inputs;
        let output = index / window / inputs;
        let block = (output / 4 * window + point) * padded * 4;
        quads[block + input * 4 + output % 4] = *weight;
    }
    quads
}

/// Веса для `picture_own.wgsl`: четвёрка каналов, точка окна, канал.
fn own_quads(kernel: &Kernel) -> Vec<f32> {
    let window = (kernel.side * kernel.side) as usize;
    let mut quads = vec![0.0; kernel.weight.len()];
    for (index, weight) in kernel.weight.iter().enumerate() {
        let (channel, point) = (index / window, index % window);
        quads[(channel / 4 * window + point) * 4 + channel % 4] = *weight;
    }
    quads
}
