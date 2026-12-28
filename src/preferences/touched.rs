//! Раздел настроек, который человек правил у себя в окне.

/// Каким раздел ему показали и каким он стал. Берут из него только то, что человек тронул: остальное, пока он смотрел, могла сменить
/// и чужая программа, и вернуть раздел целиком значило бы это отменить.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Touched<Section> {
    pub shown: Section,
    pub wanted: Section,
}

impl<Section: PartialEq> Touched<Section> {
    /// `None` — ничего не тронули.
    pub fn between(shown: Section, wanted: Section) -> Option<Self> {
        (shown != wanted).then_some(Self { shown, wanted })
    }
}

impl<Section> Touched<Section> {
    /// То же, но словами хозяина настроек: у панели они бывают свои.
    pub fn map<Other>(self, in_words_of: impl Fn(Section) -> Other) -> Touched<Other> {
        Touched {
            shown: in_words_of(self.shown),
            wanted: in_words_of(self.wanted),
        }
    }
}
