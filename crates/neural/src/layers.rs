//! Обычные слои. Каждый проверяет, что размеры весов подходят к размерам входа: иначе шейдер
//! молча прочитал бы чужие числа.
use crate::{
    error::Result,
    network::{Beginning, Binding, Element, NetworkBuilder, Operation, Shape, TensorId},
    weights::Weights,
};

/// Сколько чисел считает одна группа в построчных шейдерах.
const GROUP: u32 = 64;

/// Что сделать с результатом слоя.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Activation {
    Keep,
    Relu,
    /// Отрицательное не гаснет совсем, а становится впятеро меньше.
    LeakyRelu,
    Sigmoid,
    Tanh,
    /// Плавный порог через интеграл ошибок, как в Whisper.
    Gelu,
}

impl Activation {
    pub(crate) fn wgsl(self) -> String {
        if self == Self::Gelu {
            return include_str!("shaders/gelu.wgsl").to_owned();
        }
        let body = match self {
            Self::Keep | Self::Gelu => "x",
            Self::Relu => "max(x, 0.0)",
            Self::LeakyRelu => "select(0.2 * x, x, x > 0.0)",
            Self::Sigmoid => "1.0 / (1.0 + exp(-x))",
            // Большие числа tanh переполняют на части драйверов, а ответ уже равен единице.
            Self::Tanh => "tanh(clamp(x, -20.0, 20.0))",
        };
        format!("fn activate(x: f32) -> f32 {{ return {body}; }}\n")
    }
}

/// Шаг свёртки по местам.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stride {
    /// Мест на выходе столько же.
    Same,
    /// Вдвое меньше.
    Halve,
    /// Вдвое больше.
    Double,
}

pub(crate) fn number(value: u32) -> String {
    format!("{value}u")
}

impl<'w> NetworkBuilder<'w> {
    /// Каналы каждого места умножаются на таблицу весов `[групп, выходов, входов]`. Одна
    /// группа — обычный полносвязный слой, несколько — каждая группа видит только свои каналы.
    pub fn linear(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        input: TensorId,
        activation: Activation,
    ) -> Result<TensorId> {
        let ([groups, outputs, inputs], halves) = weights.get(&format!("{name}.weight"))?;
        let weight = self.constant(halves);
        let bias = self.bias(weights, name, groups * outputs)?;
        let sizes = [groups, outputs, inputs];
        self.linear_by(name, input, (weight, sizes), bias, activation)
    }

    /// То же с готовыми таблицами.
    pub(crate) fn linear_by(
        &mut self,
        name: &str,
        input: TensorId,
        (weight, [groups, outputs, inputs]): (crate::network::ConstantId, [u32; 3]),
        bias: crate::network::ConstantId,
        activation: Activation,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        if shape.channels != groups * inputs {
            return Err(self.error(format!(
                "{name}: каналов {}, а веса ждут {}",
                shape.channels,
                groups * inputs
            )));
        }
        if !inputs.is_multiple_of(8) {
            return Err(self.error(format!("{name}: число входов {inputs} не кратно восьми")));
        }
        let output = self.tensor(Shape {
            places: shape.places,
            channels: groups * outputs,
        });
        let count = self.steps() * shape.places * groups * outputs;
        self.operation(Operation {
            label: name.to_owned(),
            body: include_str!("shaders/linear.wgsl"),
            constants: vec![
                ("GROUPS", number(groups)),
                ("INPUTS", number(inputs)),
                ("OUTPUTS", number(outputs)),
                ("COUNT", number(count)),
            ],
            helpers: activation.wgsl(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("weight", Element::Halves8, weight),
                Binding::constant("bias", Element::Float, bias),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Свёртка по времени и местам. Веса `[выходов, входов на группу, рядов, мест]`. По времени
    /// смотрит только назад, поэтому звук и видео идут кусками без швов.
    pub fn conv(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        input: TensorId,
        stride: Stride,
        activation: Activation,
    ) -> Result<TensorId> {
        let ([outputs, inputs, rows, places], halves) = weights.get(&format!("{name}.weight"))?;
        let shape = self.shape(input);
        if inputs == 0 || !shape.channels.is_multiple_of(inputs) {
            return Err(self.error(format!(
                "{name}: каналов {}, а веса ждут кратное {inputs}",
                shape.channels
            )));
        }
        let groups = shape.channels / inputs;
        if !outputs.is_multiple_of(groups) || places.is_multiple_of(2) || rows == 0 {
            return Err(self.error(format!(
                "{name}: не бывает групп {groups} на {outputs} выходов и окна {rows}×{places}"
            )));
        }
        self.remember(input, rows - 1);
        let weight = self.constant(halves);
        let bias = self.bias(weights, name, outputs)?;
        let result = Shape {
            places: match stride {
                Stride::Same => shape.places,
                Stride::Halve => shape.places.div_ceil(2),
                Stride::Double => shape.places * 2,
            },
            channels: outputs,
        };
        let output = self.tensor(result);
        let count = self.steps() * result.width();
        self.operation(Operation {
            label: name.to_owned(),
            body: include_str!("shaders/conv.wgsl"),
            constants: vec![
                ("PLACES", number(shape.places)),
                ("CHANNELS", number(shape.channels)),
                ("INPUTS", number(inputs)),
                ("OUTPUTS", number(outputs)),
                ("OUTPUTS_PER_GROUP", number(outputs / groups)),
                ("RESULT_PLACES", number(result.places)),
                ("WINDOW_ROWS", number(rows)),
                ("WINDOW_PLACES", number(places)),
                ("COUNT", number(count)),
                (
                    "STRIDE",
                    match stride {
                        Stride::Same | Stride::Double => "1i".into(),
                        Stride::Halve => "2i".into(),
                    },
                ),
                ("DOUBLES", (stride == Stride::Double).to_string()),
            ],
            helpers: activation.wgsl(),
            bindings: vec![
                Binding::reads("source", Element::Float, input),
                Binding::constant("weight", Element::Halves2, weight),
                Binding::constant("bias", Element::Float, bias),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Память GRU: каждый ряд считается по предыдущему, а последний переходит в следующий
    /// прогон.
    pub fn gru(&mut self, weights: &Weights<'w>, name: &str, input: TensorId) -> Result<TensorId> {
        /// Клеток в одной группе: столько Vulkan обещает не всегда, но на этом держится скорость.
        const MAX_CELLS: u32 = 256;
        let ([gates, cells, inputs], from_input) = weights.get(&format!("{name}.input"))?;
        let ([_, _, own], from_cells) = weights.get(&format!("{name}.hidden"))?;
        let ([sides, _, _], bias) = weights.get(&format!("{name}.bias"))?;
        let width = self.shape(input).width();
        let fits = gates == 3 && sides == 2 && own == cells && inputs == width;
        if !fits || !inputs.is_multiple_of(8) || !cells.is_multiple_of(8) || cells > MAX_CELLS {
            return Err(self.error(format!(
                "{name}: вход {width}, а веса на {inputs} входов и {cells} клеток"
            )));
        }
        let from_input = self.constant(from_input);
        let from_cells = self.constant(from_cells);
        let bias = self.constant(bias);
        let cells_state = self.state(Beginning::Numbers(vec![0.0; cells as usize]));
        let output = self.tensor(Shape::flat(cells));
        self.operation(Operation {
            label: name.to_owned(),
            body: include_str!("shaders/gru.wgsl"),
            constants: vec![("CELLS", number(cells)), ("INPUTS", number(inputs))],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("from_input", Element::Halves8, from_input),
                Binding::constant("from_cells", Element::Halves8, from_cells),
                Binding::constant("bias", Element::Halves2, bias),
                Binding::state("kept", Element::Float, cells_state),
                Binding::writes("result", output),
            ],
            groups: 1,
        });
        Ok(output)
    }

    /// Складывает числа поэлементно.
    pub fn add(&mut self, label: &str, first: TensorId, second: TensorId) -> Result<TensorId> {
        let shape = self.shape(first);
        if shape.width() != self.shape(second).width() {
            return Err(self.error(format!("{label}: складываются разные размеры")));
        }
        let output = self.tensor(shape);
        let count = self.steps() * shape.width();
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/add.wgsl"),
            constants: vec![("COUNT", number(count))],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("first", Element::Float, first),
                Binding::reads("second", Element::Float, second),
                Binding::writes("result", output),
            ],
            groups: count.div_ceil(GROUP),
        });
        Ok(output)
    }

    /// Сдвиг результата. Слой без сдвига получает нули: отдельный шейдер ради этого не нужен.
    pub(crate) fn bias(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        outputs: u32,
    ) -> Result<crate::network::ConstantId> {
        let name = format!("{name}.bias");
        if !weights.has(&name) {
            return Ok(self.table(&vec![0f32; outputs as usize]));
        }
        self.numbers(weights, &name, outputs)
    }

    /// Короткий ряд весов обычными числами: их складывают и умножают поштучно.
    pub(crate) fn numbers(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        expected: u32,
    ) -> Result<crate::network::ConstantId> {
        let ([count], halves) = weights.get(name)?;
        if count != expected {
            return Err(self.error(format!("{name}: чисел {count}, а нужно {expected}")));
        }
        let numbers: Vec<f32> = halves
            .as_chunks::<2>()
            .0
            .iter()
            .map(|half| half::f16::from_le_bytes(*half).to_f32())
            .collect();
        Ok(self.table(&numbers))
    }
}
