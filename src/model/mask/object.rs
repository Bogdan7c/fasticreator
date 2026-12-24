//! Предмет, который показал человек: по этому его вырезают во всём клипе.
use crate::model::time::Time;

/// Чем точка приходится предмету.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClueSide {
    Object,
    /// Лишнее: этого в маске быть не должно.
    Extra,
}

/// Точка в долях сторон кадра файла.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectClue {
    pub at: [f32; 2],
    pub side: ClueSide,
}

/// Каким сделать край.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ObjectEdge {
    /// Чёткий: предметы, техника, силуэты.
    Hard,
    #[default]
    Soft,
    /// Волосы, шерсть, ветки: широкая полоса и просветы внутри.
    Hair,
}

impl ObjectEdge {
    pub const ALL: [Self; 3] = [Self::Hard, Self::Soft, Self::Hair];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hard => "Hard",
            Self::Soft => "Soft",
            Self::Hair => "Hair",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaskObject {
    /// Кадр файла, на котором показали предмет: время исходника, а не клипа. Поэтому разрез и новая скорость его не
    /// портят.
    pub shown_at: Time,
    /// Рамка вокруг предмета: левый, верхний, правый и нижний край в долях кадра.
    pub frame: Option<[f32; 4]>,
    pub clues: Vec<ObjectClue>,
    /// Какое из прочтений сети выбрал человек: вещь целиком или её часть. `None` — решает сеть.
    pub reading: Option<u8>,
    pub edge: ObjectEdge,
}

impl MaskObject {
    /// Назван ли предмет: одними лишними точками его не назвать.
    pub fn is_named(&self) -> bool {
        let is_object = |clue: &ObjectClue| clue.side == ClueSide::Object;
        let sides = self.frame.iter().flatten();
        let points = self.clues.iter().flat_map(|clue| &clue.at);
        (self.frame.is_some() || self.clues.iter().any(is_object))
            && sides.chain(points).all(|side| side.is_finite())
    }
}
