//! Описание сети: какие числа между операциями ходят и что операции с ними делают.
//!
//! Все числа лежат рядами: ряд — один шаг времени, внутри ряда места (частоты, пиксели), у
//! каждого места каналы подряд. Сеть собирается под постоянное число рядов за прогон, поэтому
//! все размеры становятся постоянными шейдера, и драйвер разворачивает циклы сам.
use crate::error::{NeuralError, Result};
use gpu::{Buffer, ComputePipeline, ComputeSpec, Gpu, Purpose, Slice};
use std::{collections::HashMap, fmt::Write, time::Duration};

/// Дольше исправная видеокарта веса не принимает.
const UPLOAD_PATIENCE: Duration = Duration::from_secs(20);

/// Больше групп по одной оси Vulkan не обещает.
const MAX_GROUPS: u32 = 65_535;

/// Размер одного ряда.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub places: u32,
    pub channels: u32,
}

impl Shape {
    /// Ряд без деления на места.
    pub const fn flat(channels: u32) -> Self {
        Self {
            places: 1,
            channels,
        }
    }

    pub const fn width(self) -> u32 {
        self.places * self.channels
    }
}

/// Числа, которые одна операция пишет, а другие читают.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TensorId(usize);

/// Неизменные числа: веса и таблицы.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConstantId(usize);

/// Числа, которые переживают прогон и меняются операцией.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StateId(usize);

/// Вид на числа: одни и те же числа операции могут делить на места по-разному.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Tensor {
    shape: Shape,
    pub(crate) storage: usize,
}

/// Где числа лежат на самом деле.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Storage {
    /// Чисел в ряду.
    pub(crate) width: u32,
    /// Сколько рядов прошлого прогона лежит перед новыми. Их просит операция, которой нужно
    /// заглянуть назад.
    pub(crate) history: u32,
}

/// Как шейдер видит буфер.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Float,
    Float2,
    Float4,
    Uint,
    /// Восемь чисел половинной точности.
    Halves8,
    /// Два числа половинной точности.
    Halves2,
}

impl Element {
    const fn wgsl(self) -> &'static str {
        match self {
            Self::Float => "f32",
            Self::Float2 => "vec2f",
            Self::Float4 => "vec4f",
            Self::Uint | Self::Halves2 => "u32",
            Self::Halves8 => "vec4u",
        }
    }

    /// Сколько отдельных чисел в одном элементе.
    const fn numbers(self) -> u32 {
        match self {
            Self::Float | Self::Uint => 1,
            Self::Float2 | Self::Halves2 => 2,
            Self::Float4 => 4,
            Self::Halves8 => 8,
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Source {
    Reads(TensorId),
    Writes(TensorId),
    Constant(ConstantId),
    State(StateId),
}

/// Вход или выход операции. В шейдере он виден под своим именем, а рядом лежит постоянная
/// `ИМЯ_start` — номер элемента, с которого начинается первый новый ряд.
#[derive(Clone, Copy, Debug)]
pub struct Binding {
    name: &'static str,
    element: Element,
    source: Source,
}

impl Binding {
    pub const fn reads(name: &'static str, element: Element, tensor: TensorId) -> Self {
        Self {
            name,
            element,
            source: Source::Reads(tensor),
        }
    }

    pub const fn writes(name: &'static str, tensor: TensorId) -> Self {
        Self {
            name,
            element: Element::Float,
            source: Source::Writes(tensor),
        }
    }

    pub const fn constant(name: &'static str, element: Element, constant: ConstantId) -> Self {
        Self {
            name,
            element,
            source: Source::Constant(constant),
        }
    }

    pub const fn state(name: &'static str, state: StateId) -> Self {
        Self {
            name,
            element: Element::Float,
            source: Source::State(state),
        }
    }
}

/// Операция: тело шейдера, постоянные к нему и буферы.
pub struct Operation {
    pub label: String,
    /// Тело шейдера. Объявления буферов, постоянные и `STEPS` дописываются сверху.
    pub body: &'static str,
    /// Постоянные шейдера: имя и значение на WGSL.
    pub constants: Vec<(&'static str, String)>,
    /// Дополнительные функции, которыми пользуется тело.
    pub helpers: String,
    pub bindings: Vec<Binding>,
    /// Сколько групп запустить.
    pub groups: u32,
}

/// Буфер операции: свой у каждого прогона или общий.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Place {
    Tensor(TensorId),
    Constant(ConstantId),
    State(StateId),
}

pub(crate) struct Compiled {
    pub(crate) label: String,
    pub(crate) pipeline: ComputePipeline,
    pub(crate) places: Vec<Place>,
    pub(crate) groups: u32,
}

/// Готовая сеть: веса в видеопамяти и собранные шейдеры. Неизменна, поэтому ею одновременно
/// пользуются сколько угодно прогонов.
pub struct Network {
    pub(crate) name: String,
    pub(crate) steps: u32,
    pub(crate) tensors: Vec<Tensor>,
    pub(crate) storages: Vec<Storage>,
    pub(crate) constants: Vec<Buffer>,
    /// С чего начинается каждое состояние.
    pub(crate) first_states: Vec<Buffer>,
    pub(crate) operations: Vec<Compiled>,
}

impl Network {
    /// Сколько рядов сеть считает за прогон.
    pub fn steps(&self) -> u32 {
        self.steps
    }

    pub fn shape(&self, tensor: TensorId) -> Shape {
        self.tensors[tensor.0].shape
    }

    /// Сколько видеопамяти занимают веса.
    pub fn bytes(&self) -> u64 {
        self.constants
            .iter()
            .chain(&self.first_states)
            .map(Buffer::size)
            .sum()
    }

    pub(crate) fn storage_bytes(&self, storage: &Storage) -> u64 {
        u64::from(storage.width) * u64::from(storage.history + self.steps) * 4
    }

    pub(crate) fn storage(&self, tensor: TensorId) -> (usize, Storage) {
        let index = self.tensors[tensor.0].storage;
        (index, self.storages[index])
    }
}

impl ConstantId {
    pub(crate) const fn index(self) -> usize {
        self.0
    }
}

impl StateId {
    pub(crate) const fn index(self) -> usize {
        self.0
    }
}

/// Собирает сеть слой за слоем. Операции исполняются в том порядке, в каком добавлены.
pub struct NetworkBuilder {
    name: String,
    steps: u32,
    tensors: Vec<Tensor>,
    storages: Vec<Storage>,
    constants: Vec<Vec<u8>>,
    states: Vec<Vec<f32>>,
    operations: Vec<Operation>,
}

impl NetworkBuilder {
    /// `steps` — сколько рядов сеть считает за один прогон.
    pub fn new(name: &str, steps: u32) -> Self {
        Self {
            name: name.to_owned(),
            steps,
            tensors: Vec::new(),
            storages: Vec::new(),
            constants: Vec::new(),
            states: Vec::new(),
            operations: Vec::new(),
        }
    }

    pub fn steps(&self) -> u32 {
        self.steps
    }

    pub(crate) fn error(&self, reason: impl std::fmt::Display) -> NeuralError {
        NeuralError::Network {
            network: self.name.clone(),
            reason: reason.to_string(),
        }
    }

    /// Заводит числа: вход сети или результат операции.
    pub fn tensor(&mut self, shape: Shape) -> TensorId {
        self.storages.push(Storage {
            width: shape.width(),
            history: 0,
        });
        self.view(shape, self.storages.len() - 1)
    }

    fn view(&mut self, shape: Shape, storage: usize) -> TensorId {
        self.tensors.push(Tensor { shape, storage });
        TensorId(self.tensors.len() - 1)
    }

    /// Те же числа, поделённые на места иначе. Ничего не копирует.
    pub fn reshape(&mut self, tensor: TensorId, shape: Shape) -> Result<TensorId> {
        let Tensor {
            shape: known,
            storage,
        } = self.tensors[tensor.0];
        if known.width() != shape.width() {
            return Err(self.error(format!("{known:?} не превращается в {shape:?}")));
        }
        Ok(self.view(shape, storage))
    }

    /// Те же числа одним местом.
    pub fn flatten(&mut self, tensor: TensorId) -> TensorId {
        let Tensor { shape, storage } = self.tensors[tensor.0];
        self.view(Shape::flat(shape.width()), storage)
    }

    pub fn shape(&self, tensor: TensorId) -> Shape {
        self.tensors[tensor.0].shape
    }

    /// Хранить столько рядов прошлого прогона: операция будет заглядывать назад.
    pub fn remember(&mut self, tensor: TensorId, rows: u32) {
        let history = &mut self.storages[self.tensors[tensor.0].storage].history;
        *history = rows.max(*history);
    }

    /// Таблица, которой нет в весах: окно, волны, границы полос.
    pub fn table<T: bytemuck::NoUninit>(&mut self, numbers: &[T]) -> ConstantId {
        self.constant(bytemuck::cast_slice(numbers).to_vec())
    }

    pub(crate) fn constant(&mut self, bytes: Vec<u8>) -> ConstantId {
        self.constants.push(bytes);
        ConstantId(self.constants.len() - 1)
    }

    /// Состояние с начальным значением.
    pub fn state(&mut self, first: Vec<f32>) -> StateId {
        self.states.push(first);
        StateId(self.states.len() - 1)
    }

    pub fn operation(&mut self, operation: Operation) {
        self.operations.push(operation);
    }

    /// Собирает шейдеры и отправляет веса в видеопамять.
    pub fn finish(self, gpu: &Gpu) -> Result<Network> {
        for storage in &self.storages {
            if storage.history > self.steps {
                return Err(self.error(format!(
                    "прошлое ({}) длиннее прогона ({})",
                    storage.history, self.steps
                )));
            }
        }
        // Одинаковые слои получают один шейдер: сборка каждого — это миллисекунды.
        let mut ready: HashMap<String, ComputePipeline> = HashMap::new();
        let mut operations = Vec::with_capacity(self.operations.len());
        for operation in &self.operations {
            if operation.groups > MAX_GROUPS {
                return Err(self.error(format!(
                    "{}: групп {}, предел {MAX_GROUPS}",
                    operation.label, operation.groups
                )));
            }
            let wgsl = self.shader(operation)?;
            let pipeline = match ready.get(&wgsl) {
                Some(pipeline) => pipeline.clone(),
                None => {
                    let pipeline = gpu.create_compute_pipeline(&ComputeSpec {
                        label: &format!("{}/{}", self.name, operation.label),
                        wgsl: &wgsl,
                        entry: "main",
                    })?;
                    ready.insert(wgsl, pipeline.clone());
                    pipeline
                }
            };
            operations.push(Compiled {
                label: operation.label.clone(),
                pipeline,
                places: operation
                    .bindings
                    .iter()
                    .map(|binding| match binding.source {
                        Source::Reads(tensor) | Source::Writes(tensor) => Place::Tensor(tensor),
                        Source::Constant(constant) => Place::Constant(constant),
                        Source::State(state) => Place::State(state),
                    })
                    .collect(),
                groups: operation.groups,
            });
        }
        let (constants, first_states) = self.upload(gpu)?;
        Ok(Network {
            name: self.name,
            steps: self.steps,
            tensors: self.tensors,
            storages: self.storages,
            constants,
            first_states,
            operations,
        })
    }

    /// Полный текст шейдера: объявления, постоянные и тело.
    fn shader(&self, operation: &Operation) -> Result<String> {
        let mut text = format!("const STEPS: u32 = {}u;\n", self.steps);
        for (name, value) in &operation.constants {
            // Запись в строку не бывает неудачной.
            let _ = writeln!(text, "const {name} = {value};");
        }
        for (number, binding) in operation.bindings.iter().enumerate() {
            let Binding {
                name,
                element,
                source,
            } = binding;
            let access = match source {
                Source::Reads(_) | Source::Constant(_) => "read",
                Source::Writes(_) | Source::State(_) => "read_write",
            };
            let start = match source {
                Source::Reads(tensor) | Source::Writes(tensor) => {
                    let storage = self.storages[self.tensors[tensor.0].storage];
                    storage.history * storage.width
                }
                Source::Constant(_) | Source::State(_) => 0,
            };
            if start % element.numbers() != 0 {
                return Err(self.error(format!(
                    "{}: {name} начинается посреди элемента",
                    operation.label
                )));
            }
            let _ = writeln!(
                text,
                "@group(0) @binding({number}) var<storage, {access}> {name}: array<{}>;\n\
                 const {name}_start: u32 = {}u;",
                element.wgsl(),
                start / element.numbers()
            );
        }
        text.push_str(&operation.helpers);
        text.push_str(operation.body);
        Ok(text)
    }

    /// Отправляет неизменные числа одной записью и ждёт её: сеть отдаётся уже готовой.
    fn upload(&self, gpu: &Gpu) -> Result<(Vec<Buffer>, Vec<Buffer>)> {
        let states = self
            .states
            .iter()
            .map(|numbers| bytemuck::cast_slice(numbers));
        let total = self
            .constants
            .iter()
            .map(Vec::as_slice)
            .chain(states.clone())
            .map(|bytes| bytes.len() as u64)
            .sum();
        gpu.make_room(total)?;
        let mut computation = gpu.computation()?;
        let mut send = |bytes: &[u8]| -> Result<Buffer> {
            let buffer = gpu.create_storage(Purpose::Model, bytes.len() as u64)?;
            let to = Slice {
                buffer: &buffer,
                offset: 0,
            };
            computation.write(to, bytes)?;
            Ok(buffer)
        };
        let constants = self
            .constants
            .iter()
            .map(|bytes| send(bytes))
            .collect::<Result<_>>()?;
        let states = states.map(&mut send).collect::<Result<_>>()?;
        let submission = computation.submit()?;
        gpu.wait(submission, UPLOAD_PATIENCE)?;
        Ok((constants, states))
    }
}
