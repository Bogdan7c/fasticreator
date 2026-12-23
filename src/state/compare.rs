//! Сравнение кадра с образцом или с ним же до правки: шторка в плеере.
use egui::TextureId;

/// С чем сравнивают кадр.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Against {
    /// Тот же кадр без правок выбранного клипа.
    #[default]
    Before,
    /// Кадр, который взяли за образец.
    Sample,
}

/// О чём просит панель. Исполняет владелец образца до следующего кадра окна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareWish {
    /// Взять за образец кадр, который сейчас на экране.
    TakeSample,
    /// Подогнать цвет клипа под образец.
    Match,
}

/// Чем владелец образца занят прямо сейчас.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompareWork {
    #[default]
    Idle,
    Taking,
    Matching,
}

/// Готовое для показа.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShownCompare {
    /// Картинка слева от шторки.
    pub left: Option<TextureId>,
    /// Как зовут образец. `None` — его ещё не брали.
    pub sample: Option<String>,
    pub work: CompareWork,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CompareView {
    pub is_open: bool,
    pub against: Against,
    /// Где стоит шторка, в долях ширины кадра.
    pub divider: f32,
    pub wish: Option<CompareWish>,
    pub shown: ShownCompare,
}

impl CompareView {
    pub const MIDDLE: f32 = 0.5;

    /// Открывает и закрывает сравнение. Если образец уже есть, сравнивают с ним.
    pub fn toggle(&mut self) {
        self.is_open = !self.is_open;
        if self.is_open && self.shown.sample.is_some() {
            self.against = Against::Sample;
        }
    }

    /// Сравнивают ли сейчас с образцом.
    pub fn is_against_sample(&self) -> bool {
        self.is_open && self.against == Against::Sample
    }
}

impl Default for CompareView {
    fn default() -> Self {
        Self {
            is_open: false,
            against: Against::default(),
            divider: Self::MIDDLE,
            wish: None,
            shown: ShownCompare::default(),
        }
    }
}
