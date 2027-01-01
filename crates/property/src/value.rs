//! Значение ручки и ход между двумя значениями.
use crate::{Curve, Form, Gradient, Grid, Id};

/// Значение одной ручки.
#[derive(Debug, Clone, PartialEq)]
pub enum KnobValue {
    /// Дробное или целое: какое именно, знает ручка.
    Number(f32),
    Flag(bool),
    /// Вариант списка по его имени. Номер сбился бы, появись новый вариант в середине.
    Choice(Id),
    /// Цвет, каким его видно на экране, и непрозрачность. Число больше единицы ярче белого.
    Color([f32; 4]),
    Vector2([f32; 2]),
    Vector3([f32; 3]),
    Vector4([f32; 4]),
    Curve(Curve),
    Gradient(Gradient),
    Grid(Grid),
    Form(Form),
}

essence::essence! {
    enum KnobValue {
        Number(part), Flag(part), Choice(part), Color(part), Vector2(part), Vector3(part),
        Vector4(part), Curve(part), Gradient(part), Grid(part), Form(part),
    }
}

impl KnobValue {
    pub const fn number(&self) -> Option<f32> {
        match self {
            Self::Number(number) => Some(*number),
            _ => None,
        }
    }

    /// Числа вектора. `None` — значение другого вида, в том числе цвет.
    pub fn vector(&self) -> Option<&[f32]> {
        match self {
            Self::Vector2(_) | Self::Vector3(_) | Self::Vector4(_) => Some(self.numbers()),
            _ => None,
        }
    }

    /// Вектор той же длины с другими числами. `None` — это не вектор или чисел не столько.
    pub fn with_vector(&self, parts: &[f32]) -> Option<Self> {
        match self {
            Self::Vector2(_) => parts.try_into().ok().map(Self::Vector2),
            Self::Vector3(_) => parts.try_into().ok().map(Self::Vector3),
            Self::Vector4(_) => parts.try_into().ok().map(Self::Vector4),
            _ => None,
        }
    }

    /// Числа значения, которые можно менять порознь. У остальных видов их нет.
    pub fn numbers(&self) -> &[f32] {
        match self {
            Self::Number(number) => std::slice::from_ref(number),
            Self::Flag(_)
            | Self::Choice(_)
            | Self::Curve(_)
            | Self::Gradient(_)
            | Self::Grid(_)
            | Self::Form(_) => &[],
            Self::Vector2(parts) => parts,
            Self::Vector3(parts) => parts,
            Self::Color(parts) | Self::Vector4(parts) => parts,
        }
    }

    fn numbers_mut(&mut self) -> &mut [f32] {
        match self {
            Self::Number(number) => std::slice::from_mut(number),
            Self::Flag(_)
            | Self::Choice(_)
            | Self::Curve(_)
            | Self::Gradient(_)
            | Self::Grid(_)
            | Self::Form(_) => &mut [],
            Self::Vector2(parts) => parts,
            Self::Vector3(parts) => parts,
            Self::Color(parts) | Self::Vector4(parts) => parts,
        }
    }

    /// То же значение, у которого каждое число заменено.
    #[must_use]
    pub fn map(mut self, change: impl Fn(f32) -> f32) -> Self {
        for number in self.numbers_mut() {
            *number = change(*number);
        }
        self
    }

    /// То же по виду значение с другими числами. `None` — чисел не столько или менять их порознь нельзя.
    pub fn with_numbers(&self, numbers: &[f32]) -> Option<Self> {
        let mut changed = self.clone();
        let parts = changed.numbers_mut();
        if parts.is_empty() || parts.len() != numbers.len() {
            return None;
        }
        parts.copy_from_slice(numbers);
        Some(changed)
    }

    /// Кривая, градиент и сетка из негодных чисел не собираются вовсе.
    pub fn is_finite(&self) -> bool {
        let is_sound = match self {
            Self::Form(form) => form.is_finite(),
            _ => true,
        };
        is_sound && self.numbers().iter().all(|number| number.is_finite())
    }

    /// Значение на пути от этого к `next`. То, что нельзя смешать, держится до следующего ключа.
    #[must_use]
    pub fn blended(&self, next: &Self, progress: f32) -> Self {
        match (self, next) {
            (Self::Curve(from), Self::Curve(to)) => return Self::Curve(from.blended(to, progress)),
            (Self::Gradient(from), Self::Gradient(to)) => {
                return Self::Gradient(from.blended(to, progress));
            }
            (Self::Grid(from), Self::Grid(to)) => return Self::Grid(from.blended(to, progress)),
            (Self::Form(from), Self::Form(to)) => return Self::Form(from.blended(to, progress)),
            _ => {}
        }
        let mut blended = self.clone();
        // Одного вида, но разной длины значения не бывают; разные виды смешивать нечем.
        if std::mem::discriminant(self) == std::mem::discriminant(next) {
            for (number, target) in blended.numbers_mut().iter_mut().zip(next.numbers()) {
                *number += (target - *number) * progress;
            }
        }
        blended
    }
}

impl From<f32> for KnobValue {
    fn from(number: f32) -> Self {
        Self::Number(number)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_blend_and_the_rest_waits_for_the_next_key() {
        let blend = |from: KnobValue, to: KnobValue| from.blended(&to, 0.25);
        assert_eq!(blend(10.0.into(), 30.0.into()), KnobValue::Number(15.0));
        let (black, white) = ([0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(
            blend(KnobValue::Color(black), KnobValue::Color(white)),
            KnobValue::Color([0.25, 0.25, 0.25, 1.0])
        );
        assert_eq!(
            blend(KnobValue::Flag(false), KnobValue::Flag(true)),
            KnobValue::Flag(false)
        );
        let [round, blades] = ["round", "blades"].map(|name| Id::new(name).unwrap());
        assert_eq!(
            blend(KnobValue::Choice(round), KnobValue::Choice(blades)),
            KnobValue::Choice(round)
        );
        // Цвет и вектор из четырёх чисел — разные вещи.
        assert_eq!(
            blend(KnobValue::Color(black), KnobValue::Vector4(white)),
            KnobValue::Color(black)
        );
    }
}
