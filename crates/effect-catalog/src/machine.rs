//! Инструмент со своим расчётом: что он помнит между кадрами и какими шагами это меняет.
use crate::Shader;
use property::{Id, KnobValue, Visibility};

/// Расчёт инструмента. Шаги идут подряд от начала клипа, поэтому один и тот же момент всегда выглядит одинаково.
#[derive(Debug, Clone, PartialEq)]
pub struct Machine {
    pub(crate) steps_per_second: u32,
    /// Ручка в секундах: сколько расчёт идёт до начала клипа.
    pub(crate) warm_up: Option<Id>,
    pub(crate) memories: Vec<Memory>,
    pub(crate) steps: Vec<MachineStep>,
}

/// Память: список или сетка чисел в видеопамяти.
#[derive(Debug, Clone, PartialEq)]
pub struct Memory {
    pub(crate) id: Id,
    /// Тип одного места на языке шейдера.
    pub(crate) item: String,
    pub(crate) shape: MemoryShape,
    /// Держит ли инструмент рядом прежнюю копию: из неё читают, пока пишут новую.
    pub(crate) turns: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MemoryShape {
    /// Столько мест подряд.
    List(Count),
    /// Столько рядов; клеток в ряду столько, чтобы клетка вышла квадратной.
    Grid(Count),
}

/// Сколько чего-то: число или ручка с пределом.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Count {
    Fixed(u32),
    Knob { knob: Id, most: u32 },
}

/// Одно действие шага: шейдер, который проходит по каждому месту памяти `over`.
#[derive(Debug, Clone, PartialEq)]
pub struct MachineStep {
    pub(crate) shader: Shader,
    pub(crate) over: Id,
    /// Сколько раз подряд его повторить.
    pub(crate) repeat: Count,
    /// У каких сеток перед каждым повтором нынешнее содержимое становится прежним.
    pub(crate) turns: Vec<Id>,
    pub(crate) values: Vec<(&'static str, KnobValue)>,
    pub(crate) runs_when: Vec<Visibility>,
}

impl Machine {
    pub const fn steps_per_second(&self) -> u32 {
        self.steps_per_second
    }

    pub const fn warm_up(&self) -> Option<Id> {
        self.warm_up
    }

    pub fn memories(&self) -> &[Memory] {
        &self.memories
    }

    pub fn steps(&self) -> &[MachineStep] {
        &self.steps
    }

    /// Номер памяти с таким именем.
    pub fn place_of(&self, id: Id) -> Option<usize> {
        self.memories.iter().position(|memory| memory.id == id)
    }
}

impl Memory {
    pub const fn id(&self) -> Id {
        self.id
    }

    /// Имя в шейдере: дефис в нём нельзя.
    pub fn field(&self) -> String {
        self.id.as_str().replace('-', "_")
    }

    pub fn item(&self) -> &str {
        &self.item
    }

    pub const fn shape(&self) -> MemoryShape {
        self.shape
    }

    pub const fn turns(&self) -> bool {
        self.turns
    }
}

impl MachineStep {
    pub const fn shader(&self) -> &Shader {
        &self.shader
    }

    pub const fn over(&self) -> Id {
        self.over
    }

    pub const fn repeat(&self) -> Count {
        self.repeat
    }

    pub fn turns(&self) -> &[Id] {
        &self.turns
    }

    pub fn runs_when(&self) -> &[Visibility] {
        &self.runs_when
    }

    /// Постоянное значение поля `Params`, если его задаёт описание.
    pub fn value(&self, field: &str) -> Option<&KnobValue> {
        let mut values = self.values.iter();
        values
            .find(|(name, _)| *name == field)
            .map(|(_, value)| value)
    }
}
