//! Прибавленные детали: сколько их, во сколько раз больше станет кадр и чем за это платить.

/// Во сколько раз больше станет кадр исходника. На холсте клип остаётся прежним, а приближать его можно дальше.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DetailSize {
    /// Размер прежний, картинка чётче.
    Same,
    #[default]
    Double,
    Quadruple,
}

essence::essence! {
    enum DetailSize { Same, Double, Quadruple }
}

/// Скорость против правдивости.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DetailQuality {
    #[default]
    Fast,
    Best,
}

essence::essence! {
    enum DetailQuality { Fast, Best }
}

/// Какие детали прибавить клипу.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DetailCare {
    /// Сколько от улучшенной картинки взять, в процентах. Ноль — ничего не прибавлять.
    pub strength: u8,
    pub size: DetailSize,
    pub quality: DetailQuality,
}

essence::essence! {
    struct DetailCare { strength, size, quality }
}

impl DetailCare {
    pub const fn is_on(self) -> bool {
        self.strength > 0
    }
}
