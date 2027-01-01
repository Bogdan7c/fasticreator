//! Клип, который видно только там, где есть другой клип: видео внутри букв, картинка в форме логотипа.
use super::ids::ClipId;
use crate::model::weight::weighs;
use std::collections::HashSet;

/// Что в чужой картинке считать «есть».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MatteReading {
    /// Её непрозрачность: буквы, фигуры, графика.
    Shape,
    /// Её яркость: у съёмки прозрачных мест нет, зато есть тёмные и светлые.
    Brightness,
}

essence::essence! {
    enum MatteReading { Shape, Brightness }
}

/// Чьей картинкой клип вырезан.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matte {
    /// Клип-маска; разрезанный — всеми своими кусками. Пустым список не бывает.
    pub pieces: Vec<ClipId>,
    pub reading: MatteReading,
    /// Видно, наоборот, всё, кроме маски.
    pub is_inverted: bool,
    /// Показывать ли саму маску: обычно она нужна только своей формой.
    pub shows_source: bool,
}

essence::essence! {
    struct Matte { pieces, reading, is_inverted, shows_source }
}

impl Matte {
    pub fn new(source: ClipId, reading: MatteReading) -> Self {
        Self {
            pieces: vec![source],
            reading,
            is_inverted: false,
            shows_source: false,
        }
    }

    /// Клипы, которые нужны только своей формой. Маска, которую хоть кто-то просит показать, видна.
    pub fn hidden_sources<'a>(mattes: impl Iterator<Item = &'a Self>) -> HashSet<ClipId> {
        let (shown, hidden): (Vec<_>, Vec<_>) = mattes.partition(|matte| matte.shows_source);
        let pieces = |mattes: Vec<&'a Self>| {
            let pieces = mattes.into_iter().flat_map(|matte| &matte.pieces);
            pieces.copied().collect::<HashSet<_>>()
        };
        &pieces(hidden) - &pieces(shown)
    }
}

weighs!(Matte {
    heap: [],
    lists: [pieces],
    plain: [reading, is_inverted, shows_source],
    shared: [],
});
