//! Рисунок из файла: детали, из которых складывают графику, и память о том, откуда она пришла.
//!
//! Каждая деталь помнит, какой её прочитали. Поэтому, когда файл меняется, видно, что в ней тронула
//! рука, а что — нет: нетронутое берётся из нового файла, своё остаётся.
use super::{mask::MaskVector, shape::Shape};
use crate::model::weight::weighs;
use effect_catalog::KnobValues;

/// Прочитанный рисунок. Детали лежат снизу вверх.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub name: String,
    pub file: DrawingFile,
    pub parts: Vec<DrawnPart>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct DrawnPart {
    /// Имя из файла, единственное в рисунке.
    pub name: String,
    pub shape: Shape,
    /// Место середины от середины кадра.
    pub place: MaskVector,
}

/// Файл, из которого пришла графика.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DrawingFile {
    pub path: String,
    /// Отпечаток содержимого, прочитанного последним.
    pub print: u64,
    /// Обновлять ли графику, когда файл меняется.
    pub is_followed: bool,
    /// Во сколько раз рисунок увеличили, чтобы он встал в кадр; в миллионных долях.
    ///
    /// Обновлённый рисунок увеличивают так же: иначе новый лист сдвинул бы все детали.
    pub scale_millionths: u64,
    /// Имена всех деталей. Детали, которая тут есть, а в графике нет, больше не хотят.
    pub names: Vec<String>,
}

/// Какой деталь прочитали из файла в последний раз.
#[derive(Debug, Clone, PartialEq)]
pub struct Origin {
    pub name: String,
    /// Ручки, которым значение дал файл.
    pub values: KnobValues,
    pub place: MaskVector,
}

essence::essence! {
    struct Origin { values, place }
    apart {
        name: "подпись человека",
    }
}

/// Чем кончилось обновление графики из файла.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DrawingUpdate {
    pub added: usize,
    pub removed: usize,
    /// Детали, которых в файле больше нет, но которые правила рука: они остались.
    pub orphans: Vec<String>,
}

weighs!(Origin {
    heap: [name, values],
    lists: [],
    plain: [place],
    shared: [],
});
weighs!(DrawingFile {
    heap: [path, names],
    lists: [],
    plain: [print, is_followed, scale_millionths],
    shared: [],
});
