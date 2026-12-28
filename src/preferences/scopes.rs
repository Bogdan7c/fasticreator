//! Как расставлены цветовые приборы. Это привычка человека, а не часть проекта.
use super::described::described;
use serde::{Deserialize, Serialize};

/// Сколько приборов помещается в панель.
pub const PLACES: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    Waveform,
    Parade,
    Vectorscope,
    Histogram,
}

impl ScopeKind {
    pub const ALL: [Self; 4] = [
        Self::Waveform,
        Self::Parade,
        Self::Vectorscope,
        Self::Histogram,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Waveform => "Waveform",
            Self::Parade => "RGB parade",
            Self::Vectorscope => "Vectorscope",
            Self::Histogram => "Histogram",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScopeCount {
    One,
    Two,
    #[default]
    Three,
}

impl ScopeCount {
    pub const ALL: [(Self, &'static str); 3] =
        [(Self::One, "1"), (Self::Two, "2"), (Self::Three, "3")];
}

/// Маленький прибор поверх кадра.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmallScope {
    /// Появляется, пока крутят ручку, и сам подбирается под неё.
    #[default]
    WhileAdjusting,
    Always,
    Never,
}

impl SmallScope {
    pub const ALL: [Self; 3] = [Self::WhileAdjusting, Self::Always, Self::Never];

    pub const fn label(self) -> &'static str {
        match self {
            Self::WhileAdjusting => "While adjusting",
            Self::Always => "Always",
            Self::Never => "Never",
        }
    }
}

/// Растяжение середины векторскопа: у обычной съёмки цвета далеко до края.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VectorZoom {
    #[default]
    Whole,
    Double,
    Quadruple,
}

impl VectorZoom {
    pub const ALL: [Self; 3] = [Self::Whole, Self::Double, Self::Quadruple];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Whole => "All colors",
            Self::Double => "Zoom ×2",
            Self::Quadruple => "Zoom ×4",
        }
    }

    pub const fn factor(self) -> f32 {
        match self {
            Self::Whole => 1.0,
            Self::Double => 2.0,
            Self::Quadruple => 4.0,
        }
    }
}

/// Какую картинку изображают приборы.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Measured {
    /// То, что видно в просмотре.
    #[default]
    Result,
    /// Без открытой правки.
    BeforeCorrection,
    /// Выбранный клип без единой правки.
    Source,
}

impl Measured {
    pub const ALL: [Self; 3] = [Self::Result, Self::BeforeCorrection, Self::Source];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Result => "Result",
            Self::BeforeCorrection => "Before this correction",
            Self::Source => "Source clip",
        }
    }

    /// Подпись на кнопке.
    pub const fn short_label(self) -> &'static str {
        match self {
            Self::Result => "Result",
            Self::BeforeCorrection => "Before",
            Self::Source => "Source",
        }
    }
}

described! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct ScopeSettings {
        /// Приборы стоят на месте библиотеки.
        #[setting(window())]
        pub open: bool,
        /// Сколько приборов стоит разом.
        #[setting(window())]
        pub count: ScopeCount,
        /// Какие приборы и в каком порядке.
        #[setting(window())]
        pub kinds: [ScopeKind; PLACES],
        /// Когда маленький прибор стоит поверх кадра.
        #[setting(window())]
        pub on_picture: SmallScope,
        /// Растяжение середины векторскопа.
        #[setting(window())]
        pub zoom: VectorZoom,
        /// Какую картинку изображают приборы.
        #[setting(window())]
        pub measured: Measured,
        /// Считать только место, на которое действует открытая правка.
        #[setting(window())]
        pub only_reach: bool,
        /// Пунктир: каким след был до правки.
        #[setting(window())]
        pub trace_before: bool,
    }
}

impl Default for ScopeSettings {
    fn default() -> Self {
        Self {
            open: false,
            count: ScopeCount::default(),
            kinds: [
                ScopeKind::Waveform,
                ScopeKind::Vectorscope,
                ScopeKind::Parade,
            ],
            on_picture: SmallScope::default(),
            zoom: VectorZoom::default(),
            measured: Measured::default(),
            only_reach: false,
            trace_before: true,
        }
    }
}

impl ScopeSettings {
    /// Ставит прибор на место `place`. Если он уже стоит на другом, они меняются местами.
    pub fn with_kind(mut self, place: usize, kind: ScopeKind) -> Self {
        let Some(previous) = self.kinds.get(place).copied() else {
            return self;
        };
        for (index, stands) in self.kinds.iter_mut().enumerate() {
            if index == place {
                *stands = kind;
            } else if *stands == kind {
                *stands = previous;
            }
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_chosen_twice_swaps_places() {
        let settings = ScopeSettings::default().with_kind(0, ScopeKind::Parade);
        let expected = [
            ScopeKind::Parade,
            ScopeKind::Vectorscope,
            ScopeKind::Waveform,
        ];
        assert_eq!(settings.kinds, expected);
        let settings = settings.with_kind(1, ScopeKind::Histogram);
        assert_eq!(settings.kinds[1], ScopeKind::Histogram);
        assert_eq!(settings.with_kind(7, ScopeKind::Parade), settings);
    }
}
