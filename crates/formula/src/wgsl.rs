//! Та же программа функцией WGSL. Её зовёт любой шейдер: вершинный, эффекта, шага физики.
//!
//! Циклов в формуле нет и память она не трогает, поэтому ни ограничителя, ни проверки границ ей не нужно.
use crate::{
    Formula,
    graph::{Id, Op},
};
use std::fmt::Write as _;

/// Действия, которых у WGSL нет или они не обязаны отвечать как процессор. Это перевод [`crate::numbers`]:
/// менять можно только вместе. Вставляется в шейдер один раз, сколько бы формул в нём ни было.
pub const LIBRARY: &str = include_str!("library.wgsl");

/// Откуда шейдер берёт чужую ручку в другой момент.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OtherMoments<'a> {
    /// Движение ручек в видеопамять не положили.
    Unknown,
    /// `fn имя(place: u32, seconds: f32) -> f32`, где `place` — место в [`Formula::other_moments`].
    ReadBy(&'a str),
}

/// Формула, которую видеокарта посчитать не может.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotOnCard {
    /// Читает другую ручку в другой момент, а её движения в видеопамяти нет.
    ReadsAnotherMoment,
}

impl std::fmt::Display for NotOnCard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ReadsAnotherMoment => {
                formatter.write_str("the movement of the other knob is not in the video memory")
            }
        }
    }
}

impl std::error::Error for NotOnCard {}

impl Formula {
    /// `fn имя(i0: f32, i1: f32, …) -> array<f32, части ответа>`. Входы идут в порядке [`Formula::inputs`].
    pub fn wgsl(&self, name: &str, others: OtherMoments<'_>) -> Result<String, NotOnCard> {
        let moments = self.other_moments();
        let inputs = 0..self.inputs.len();
        let inputs: Vec<String> = inputs.map(|place| format!("i{place}: f32")).collect();
        let parts = self.graph.answers.len();
        let mut text = format!(
            "fn {name}({}) -> array<f32, {parts}> {{\n",
            inputs.join(", ")
        );
        for (place, op) in self.graph.ops.iter().enumerate() {
            // Запись в строку не бывает неудачной.
            let _ = writeln!(
                text,
                "    let v{place}: f32 = {};",
                spelled(*op, &moments, others)?
            );
        }
        let answers: Vec<String> = self.graph.answers.iter().map(value).collect();
        let _ = write!(
            text,
            "    return array<f32, {parts}>({});\n}}\n",
            answers.join(", ")
        );
        Ok(text)
    }
}

fn value(id: &Id) -> String {
    format!("v{id}")
}

fn spelled(
    op: Op,
    moments: &[(usize, usize)],
    others: OtherMoments<'_>,
) -> Result<String, NotOnCard> {
    Ok(match op {
        // Число битами: запись десятичными знаками у разных компиляторов округлилась бы по-разному.
        Op::Constant(bits) => format!("bitcast<f32>({bits}u)"),
        Op::Input(place) => format!("i{place}"),
        Op::Read {
            reference,
            part,
            moment,
        } => {
            let read = (usize::from(reference), usize::from(part));
            let place = moments.iter().position(|known| *known == read);
            match (others, place) {
                (OtherMoments::ReadBy(function), Some(place)) => {
                    format!("{function}({place}u, v{moment})")
                }
                _ => return Err(NotOnCard::ReadsAnotherMoment),
            }
        }
        Op::Negate(one) => format!("-v{one}"),
        Op::Abs(one) => format!("abs(v{one})"),
        Op::Floor(one) => format!("floor(v{one})"),
        Op::Sqrt(one) => format!("formula_sqrt(v{one})"),
        Op::Sin(one) => format!("formula_sin(v{one})"),
        Op::Exp(one) => format!("formula_exp(v{one})"),
        Op::Ln(one) => format!("formula_ln(v{one})"),
        Op::Finish(one) => format!("formula_finish(v{one})"),
        Op::Add(one, two) => format!("v{one} + v{two}"),
        Op::Subtract(one, two) => format!("v{one} - v{two}"),
        Op::Multiply(one, two) => format!("v{one} * v{two}"),
        Op::Divide(one, two) => format!("formula_divide(v{one}, v{two})"),
        Op::Atan2(one, two) => format!("formula_atan2(v{one}, v{two})"),
        Op::Rand(one, two) => format!("formula_rand(v{one}, v{two})"),
        Op::Less(one, two) => format!("select(0.0, 1.0, v{one} < v{two})"),
        Op::Equal(one, two) => format!("select(0.0, 1.0, v{one} == v{two})"),
        Op::Select(one, two, three) => format!("select(v{three}, v{two}, v{one} != 0.0)"),
    })
}
