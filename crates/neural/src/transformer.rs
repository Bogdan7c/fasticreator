//! Слои трансформера: сети, где каждый ряд сам решает, на какие другие ряды смотреть.
use crate::{
    error::Result,
    layers::{Activation, number},
    network::{Binding, Element, NetworkBuilder, Operation, Shape, StateId, TensorId},
    weights::Weights,
};

/// Чисел в одной голове внимания. Так устроены все модели Whisper и большинство похожих.
pub(crate) const HEAD: u32 = 64;
/// Сколько соседних рядов ведёт одна группа внимания: больше — реже читается память, но
/// больше чисел держит каждое вычисление.
const QUERIES: u32 = 8;
/// Сколько плиток полносвязного слоя группа ставит друг под другом и рядом: вместе 64.
/// Подобрано замером.
const TALL: u32 = 8;
const WIDE: u32 = 64 / TALL;
/// В таком коротком прогоне каждый вес нужен лишь пару раз, и раскладка слоя другая.
const SHORT: u32 = 16;
/// Добавка, без которой ряд из одинаковых чисел делился бы на ноль.
pub(crate) const EPSILON: &str = "1e-5";
/// Такая же добавка у сетей, которые смотрят на картинку.
pub(crate) const PICTURE_EPSILON: &str = "1e-6";

/// Запрос, ключ и значение внимания.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Attention {
    pub(crate) queries: TensorId,
    pub(crate) keys: TensorId,
    pub(crate) values: TensorId,
}

/// Имена весов полносвязной части слоя.
pub(crate) struct Think {
    pub(crate) calm: String,
    pub(crate) wide: String,
    pub(crate) narrow: String,
}

/// Запомненные ключи и значения: `rows` мест у каждого ряда прогона.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Memory {
    pub(crate) keys: StateId,
    pub(crate) values: StateId,
    pub(crate) rows: u32,
}

/// Сколько мест памяти уже заполнено.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Known {
    /// Вся.
    Everything,
    /// До места, номер которого лежит в этих числах, включительно: по одному на ряд прогона.
    UpTo(TensorId),
}

impl<'w> NetworkBuilder<'w> {
    /// Полносвязный слой для больших таблиц весов `[выходов, входов]`. Сдвига может не быть.
    pub(crate) fn dense(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        input: TensorId,
        activation: Activation,
    ) -> Result<TensorId> {
        let ([outputs, inputs], halves) = weights.get(&format!("{name}.weight"))?;
        let weight = self.constant(halves);
        let bias = self.bias(weights, name, outputs)?;
        self.dense_by(name, input, (weight, [outputs, inputs]), bias, activation)
    }

    /// То же с готовыми таблицами: одна и та же бывает нужна дважды.
    pub(crate) fn dense_by(
        &mut self,
        name: &str,
        input: TensorId,
        (weight, [outputs, inputs]): (crate::network::ConstantId, [u32; 2]),
        bias: crate::network::ConstantId,
        activation: Activation,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        if shape.channels != inputs || !inputs.is_multiple_of(8) {
            return Err(self.error(format!(
                "{name}: каналов {}, а веса ждут {inputs}, кратное восьми",
                shape.channels
            )));
        }
        let output = self.tensor(Shape {
            places: shape.places,
            channels: outputs,
        });
        let rows = self.steps() * shape.places;
        let (body, across, groups) = if rows <= SHORT {
            let across = outputs.div_ceil(8);
            let body = include_str!("shaders/dense_short.wgsl");
            (body, across, across * rows.div_ceil(4))
        } else {
            let across = outputs.div_ceil(4 * WIDE);
            let body = include_str!("shaders/dense.wgsl");
            (body, across, across * rows.div_ceil(4 * TALL))
        };
        self.operation(Operation {
            label: name.to_owned(),
            body,
            constants: vec![
                ("INPUTS", number(inputs)),
                ("OUTPUTS", number(outputs)),
                ("ROWS", number(rows)),
                ("TALL", number(TALL)),
                ("WIDE", number(WIDE)),
                ("ACROSS", number(across)),
            ],
            helpers: activation.wgsl(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("weight", Element::Halves8, weight),
                Binding::constant("bias", Element::Float, bias),
                Binding::writes("result", output),
            ],
            groups,
        });
        Ok(output)
    }

    /// Приводит числа каждого места к нулевому среднему и единичному разбросу.
    pub(crate) fn layer_norm(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        input: TensorId,
        activation: Activation,
    ) -> Result<TensorId> {
        self.layer_norm_with(weights, name, input, EPSILON, activation)
    }

    /// То же с другой добавкой к разбросу: у каждой сети она своя.
    pub(crate) fn layer_norm_with(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        input: TensorId,
        epsilon: &str,
        activation: Activation,
    ) -> Result<TensorId> {
        let width = self.shape(input).channels;
        let scale = self.numbers(weights, &format!("{name}.weight"), width)?;
        let bias = self.numbers(weights, &format!("{name}.bias"), width)?;
        self.layer_norm_by(name, input, [scale, bias], epsilon, activation)
    }

    /// То же с готовыми таблицами: растяжение и сдвиг, по числу на канал.
    pub(crate) fn layer_norm_by(
        &mut self,
        name: &str,
        input: TensorId,
        [scale, bias]: [crate::network::ConstantId; 2],
        epsilon: &str,
        activation: Activation,
    ) -> Result<TensorId> {
        let shape = self.shape(input);
        let width = shape.channels;
        let rows = self.steps() * shape.places;
        if !width.is_multiple_of(4) {
            return Err(self.error(format!("{name}: ширина {width} не кратна четырём")));
        }
        let output = self.tensor(shape);
        self.operation(Operation {
            label: name.to_owned(),
            body: include_str!("shaders/layer_norm.wgsl"),
            constants: vec![
                ("WIDTH", number(width)),
                ("ROWS", number(rows)),
                ("EPSILON", epsilon.into()),
            ],
            helpers: activation.wgsl(),
            bindings: vec![
                Binding::reads("source", Element::Float4, input),
                Binding::constant("weight", Element::Float4, scale),
                Binding::constant("bias", Element::Float4, bias),
                Binding::writes("result", output),
            ],
            groups: rows.div_ceil(8),
        });
        Ok(output)
    }

    /// Каждый ряд прогона смотрит на все ряды этого же прогона.
    pub(crate) fn attend_all(&mut self, label: &str, from: Attention) -> Result<TensorId> {
        let shape = self.shape(from.queries);
        let heads = self.heads(label, shape)?;
        let output = self.tensor(shape);
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/attend_all.wgsl"),
            constants: vec![
                ("HEADS", number(heads)),
                ("QUERIES", number(QUERIES)),
                ("SCALE", scale()),
            ],
            helpers: String::new(),
            bindings: vec![
                Binding::reads("queries", Element::Float4, from.queries),
                Binding::reads("keys", Element::Float4, from.keys),
                Binding::reads("values", Element::Float4, from.values),
                Binding::writes("result", output),
            ],
            groups: self.steps().div_ceil(QUERIES) * heads,
        });
        Ok(output)
    }

    /// Каждый ряд прогона смотрит в свою память.
    pub(crate) fn attend_kept(
        &mut self,
        label: &str,
        queries: TensorId,
        memory: Memory,
        known: Known,
    ) -> Result<TensorId> {
        let shape = self.shape(queries);
        let heads = self.heads(label, shape)?;
        let output = self.tensor(shape);
        let mut bindings = vec![
            Binding::reads("queries", Element::Float4, queries),
            Binding::state("keys", Element::Halves8, memory.keys),
            Binding::state("values", Element::Halves8, memory.values),
        ];
        let rule = match known {
            Known::Everything => "KEPT",
            Known::UpTo(last) => {
                bindings.push(Binding::reads("last", Element::Float, last));
                "min(u32(last[last_start + row]) + 1u, KEPT)"
            }
        };
        bindings.push(Binding::writes("result", output));
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/attend_kept.wgsl"),
            constants: vec![
                ("HEADS", number(heads)),
                ("KEPT", number(memory.rows)),
                ("SCALE", scale()),
            ],
            helpers: format!("fn known_rows(row: u32) -> u32 {{ return {rule}; }}\n"),
            bindings,
            groups: self.steps() * heads,
        });
        Ok(output)
    }

    /// Кладёт ряды прогона в память. `place` — выражение WGSL: в какой ряд памяти попадёт ряд
    /// `row`; `at` — числа, которые в нём участвуют.
    pub(crate) fn keep(
        &mut self,
        label: &str,
        rows: TensorId,
        memory: StateId,
        place: &str,
        at: Option<TensorId>,
    ) -> Result<()> {
        let width = self.shape(rows).width();
        if !width.is_multiple_of(8) {
            return Err(self.error(format!("{label}: ширина {width} не кратна восьми")));
        }
        let mut bindings = vec![
            Binding::reads("source", Element::Float4, rows),
            Binding::state("memory", Element::Halves8, memory),
        ];
        bindings.extend(at.map(|at| Binding::reads("at", Element::Float, at)));
        self.operation(Operation {
            label: label.to_owned(),
            body: include_str!("shaders/keep.wgsl"),
            constants: vec![("WIDTH", number(width))],
            helpers: format!("fn kept_row(row: u32) -> u32 {{ return {place}; }}\n"),
            bindings,
            groups: (self.steps() * width / 8).div_ceil(64),
        });
        Ok(())
    }

    /// Запрос, ключ и значение одного слоя внимания.
    pub(crate) fn ask(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        rows: TensorId,
    ) -> Result<Attention> {
        let mut part = |part: &str| {
            let name = format!("{name}.{part}");
            self.dense(weights, &name, rows, Activation::Keep)
        };
        Ok(Attention {
            queries: part("q_proj")?,
            keys: part("k_proj")?,
            values: part("v_proj")?,
        })
    }

    /// Смешивает головы и добавляет ответ внимания к рядам.
    pub(crate) fn join(
        &mut self,
        weights: &Weights<'w>,
        name: &str,
        rows: TensorId,
        answer: TensorId,
    ) -> Result<TensorId> {
        let mixed = self.dense(
            weights,
            &format!("{name}.out_proj"),
            answer,
            Activation::Keep,
        )?;
        self.add(&format!("{name}.join"), rows, mixed)
    }

    /// Два полносвязных слоя в конце каждого слоя трансформера.
    pub(crate) fn think(
        &mut self,
        weights: &Weights<'w>,
        names: &Think,
        rows: TensorId,
    ) -> Result<TensorId> {
        let calm = self.layer_norm(weights, &names.calm, rows, Activation::Keep)?;
        let wide = self.dense(weights, &names.wide, calm, Activation::Gelu)?;
        let narrow = self.dense(weights, &names.narrow, wide, Activation::Keep)?;
        self.add(&format!("{}.join", names.narrow), rows, narrow)
    }

    fn heads(&self, label: &str, shape: Shape) -> Result<u32> {
        if shape.places != 1 || !shape.channels.is_multiple_of(HEAD) {
            return Err(self.error(format!("{label}: {shape:?} не делится на головы по {HEAD}")));
        }
        Ok(shape.channels / HEAD)
    }
}

/// Произведения делятся на корень из ширины головы: иначе мягкий максимум вырождается.
fn scale() -> String {
    format!("{:?}", 1.0 / (HEAD as f32).sqrt())
}
