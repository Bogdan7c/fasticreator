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

    pub(crate) const fn doubled(self) -> Self {
        Self {
            width: self.width * 2,
            height: self.height * 2,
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
}

impl NetworkBuilder<'_> {
    /// Свёртка окном `kernel.side`. Каждый выход видит либо все каналы, либо только свой.
    /// За краями картинки — нули.
    pub(crate) fn picture_conv(
        &mut self,
        name: &str,
        kernel: &Kernel,
        (input, grid): (TensorId, Grid),
        pace: Pace,
        activation: Activation,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let outputs = kernel.outputs;
        let is_own = kernel.inputs == 1 && outputs == shape.channels;
        // Маска — картинка с одним каналом: её точки читаются по одной.
        let is_single = shape.channels == 1;
        let sees_all = kernel.inputs == shape.channels || kernel.inputs + 1 == shape.channels;
        let fits = shape.places == grid.places()
            && outputs.is_multiple_of(4)
            && kernel.side % 2 == 1
            && (is_single || shape.channels.is_multiple_of(4))
            && (is_own || sees_all);
        if !fits {
            return Err(self.error(format!(
                "{name}: картинка {shape:?} на {grid:?}, а веса {outputs}×{}×{}",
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
        let (after, stride) = match pace {
            Pace::Every => (grid, 1),
            Pace::Second => (grid.halved(), 2),
        };
        let output = self.tensor(Shape {
            places: after.places(),
            channels: outputs,
        });
        let count = after.places() * outputs / 4;
        let (element, rule) = if is_single {
            (
                Element::Float,
                "vec4f(source[source_start + place], 0.0, 0.0, 0.0)",
            )
        } else {
            let rule = "source[source_start + place * INPUTS + quad]";
            (Element::Float4, rule)
        };
        self.operation(Operation {
            label: name.to_owned(),
            body,
            constants: vec![
                ("WIDTH", number(grid.width)),
                ("HEIGHT", number(grid.height)),
                ("RESULT_WIDTH", number(after.width)),
                ("INPUTS", number(shape.channels.div_ceil(4))),
                ("OUTPUTS", number(outputs / 4)),
                ("SIDE", number(kernel.side)),
                ("STRIDE", number(stride)),
                ("COUNT", number(count)),
            ],
            helpers: format!(
                "{}fn input(place: u32, quad: u32) -> vec4f {{ return {rule}; }}\n",
                activation.wgsl()
            ),
            bindings: vec![
                Binding::reads("source", element, input),
                Binding::constant("weight", Element::Float4, weight),
                Binding::constant("bias", Element::Float4, bias),
                Binding::writes("result", output),
            ],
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
    fn quads(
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
fn all_quads(kernel: &Kernel) -> Vec<f32> {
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
