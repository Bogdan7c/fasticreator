//! Титр: всё, что документ знает о тексте клипа, кроме самих букв и места на кадре.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `style` | Шрифт, размер, цвета, обводка, тень, подложка |
//! | `parameter` | Числовые ручки: пределы, подписи, анимация |
//! | `parts` | Слова со своим видом и их судьба при правке текста |
//! | `template` | Готовые и сохранённые виды |
//! | `speech` | Когда звучит каждое слово |
//! | `edit` | Правки титра одной командой |
mod counter;
mod edit;
mod parameter;
mod parts;
mod room;
mod speech;
mod style;
mod template;
mod written;

use super::repaint::Shade;
use crate::model::inherit::{Inherit, Way, pick};
use crate::model::weight::weighs;
pub use counter::{TextCounter, can_count, counted};
pub use edit::{FontChange, PART_SIZE_LIMITS, TextEdit, TextEditError, TextRange};
pub use parameter::TextParameter;
pub use parts::{PartStyle, TextPart, TextParts, text_edit};
pub use room::{Overflow, TextRoom};
pub(crate) use speech::shared_by_letters;
pub use speech::{WordTime, WordTimes, words_of};
pub use style::{
    PlateShape, SpokenShape, TextAlignment, TextColor, TextFont, TextFormat, TextInk, TextLayer,
    TextLook, TextStyle,
};

pub(crate) use written::{KIND, LETTERS, PARTS, TEXT, WORDS};

#[cfg(any(test, feature = "test-support"))]
pub use template::whole_style;
pub use template::{TextTemplate, ready_templates};

use crate::model::{
    keyframe::{KeyframeError, ParameterTracks},
    settings::FrameSize,
    time::Time,
};

/// Происхождение субтитра — факт документа, а не подпись панели.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleOrigin {
    Manual,
    /// Распознан автоматически.
    Automatic,
}

essence::essence! {
    enum SubtitleOrigin { Manual, Automatic }
}

/// Назначение текстового клипа.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextKind {
    Title,
    Subtitle { origin: SubtitleOrigin },
}

essence::essence! {
    enum TextKind { Title, Subtitle { origin } }
}

/// Ключи ручек титра.
pub type TextKeyframes = ParameterTracks<TextParameter>;

/// Всё оформление одного текстового клипа.
#[derive(Debug, Clone, PartialEq)]
pub struct TextPresentation {
    kind: TextKind,
    style: TextStyle,
    parts: TextParts,
    keyframes: TextKeyframes,
    words: WordTimes,
}

essence::essence! {
    struct TextPresentation { kind, style, parts, keyframes, words }
}

impl TextPresentation {
    /// Оформление вида поверх новой основы. `is_same_text` — буквы у вида те же, что были у основы: иначе
    /// части текста и время слов относятся к его собственным буквам.
    pub(crate) fn inherited(&self, then: &Self, now: &Self, is_same_text: bool, way: Way) -> Self {
        let letters = if is_same_text && self.parts == then.parts && self.words == then.words {
            now
        } else {
            self
        };
        Self {
            kind: match way {
                Way::Look => now.kind,
                Way::Edits => pick(&self.kind, &then.kind, &now.kind),
            },
            style: self.style.inherited(&then.style, &now.style, way),
            parts: letters.parts.clone(),
            keyframes: self
                .keyframes
                .inherited(&then.keyframes, &now.keyframes, way),
            words: letters.words.clone(),
        }
    }
}

/// Какую часть ширины кадра занимает крупный титр.
const ACROSS: f32 = 0.9;
/// Средняя ширина заглавной буквы в долях её размера.
const LETTER_WIDTH: f32 = 0.68;
/// Крупнее этой доли высоты кадра буквы не делаются.
const TALLEST: f32 = 0.6;
/// Во сколько раз буквы нового титра меньше короткой стороны кадра.
const TITLE_SHARE: u32 = 10;
/// Субтитр мельче титра: он лежит поверх картинки и не должен её закрывать.
const SUBTITLE_SHARE: u32 = 18;

impl TextPresentation {
    /// Цвета, которыми титр покрашен постоянно, каждый один раз.
    pub fn shades(&self) -> Vec<Shade> {
        let look = &self.style.look;
        let layers = [
            TextLayer::Gradient,
            TextLayer::Outline,
            TextLayer::Glow,
            TextLayer::Shadow,
            TextLayer::Plate,
            TextLayer::Spoken,
        ];
        let layers = layers.into_iter().filter(|layer| look.is_on(*layer));
        let inks = [TextInk::Fill]
            .into_iter()
            .chain(layers.map(TextInk::Layer));
        let parts = self
            .parts
            .as_slice()
            .iter()
            .filter_map(|part| part.style.color);
        let mut shades = Vec::new();
        for shade in inks.map(|ink| look.ink(ink)).chain(parts).map(Shade::from) {
            if !shades.contains(&shade) {
                shades.push(shade);
            }
        }
        shades
    }

    pub fn title() -> Self {
        Self::new(TextKind::Title, TextStyle::default())
    }

    pub fn subtitle(origin: SubtitleOrigin) -> Self {
        Self::new(TextKind::Subtitle { origin }, TextStyle::default())
    }

    pub fn new(kind: TextKind, style: TextStyle) -> Self {
        Self {
            kind,
            style,
            parts: TextParts::default(),
            keyframes: TextKeyframes::default(),
            words: WordTimes::default(),
        }
    }

    #[must_use]
    pub fn with_parts(self, parts: TextParts) -> Self {
        Self { parts, ..self }
    }

    #[must_use]
    pub fn with_keyframes(self, keyframes: TextKeyframes) -> Self {
        Self { keyframes, ..self }
    }

    #[must_use]
    pub fn with_words(self, words: WordTimes) -> Self {
        Self { words, ..self }
    }

    /// Размер букв под кадр проекта: в 4K и в вертикальном видео титр выглядит так же, как в 1080p.
    #[must_use]
    pub fn fitted_to(mut self, frame: FrameSize) -> Self {
        let share = match self.kind {
            TextKind::Title => TITLE_SHARE,
            TextKind::Subtitle { .. } => SUBTITLE_SHARE,
        };
        self.style.format.size = (frame.width().min(frame.height()) / share) as f32;
        self
    }

    /// Крупный титр: слово из стольких букв занимает почти всю ширину кадра.
    pub fn across(mut self, letters: usize, frame: FrameSize) -> Self {
        let wanted = frame.width() as f32 * ACROSS / (letters.max(1) as f32 * LETTER_WIDTH);
        // Короткое слово упёрлось бы в высоту.
        self.style.format.size = wanted.min(frame.height() as f32 * TALLEST).round();
        self
    }

    /// Тот же титр, где число за `length` добегает до написанного.
    pub fn counting(mut self, length: Time) -> Result<Self, KeyframeError> {
        self.style.counter.enabled = true;
        for (at, done) in [(Time::ZERO, 0.0), (length, 100.0)] {
            self.keyframes.upsert(TextParameter::Counted, at, done)?;
        }
        Ok(self)
    }

    pub const fn kind(&self) -> TextKind {
        self.kind
    }

    /// Стиль без учёта анимации.
    pub(crate) const fn set_room(&mut self, room: TextRoom) {
        self.style.room = room;
    }

    pub const fn style(&self) -> &TextStyle {
        &self.style
    }

    pub const fn parts(&self) -> &TextParts {
        &self.parts
    }

    pub const fn keyframes(&self) -> &TextKeyframes {
        &self.keyframes
    }

    /// Когда звучат слова. Пусто у титра, который никто не произносит.
    pub const fn words(&self) -> &WordTimes {
        &self.words
    }

    pub(crate) const fn words_mut(&mut self) -> &mut WordTimes {
        &mut self.words
    }

    pub(crate) const fn keyframes_mut(&mut self) -> &mut TextKeyframes {
        &mut self.keyframes
    }

    /// Меняется ли сам стиль со временем. Движение букв — отдельно: его держит клип.
    pub fn changes_over_time(&self) -> bool {
        self.keyframes.changes_over_time()
    }

    /// Стиль в момент `local` шкалы клипа.
    pub fn style_at(&self, local: Time) -> TextStyle {
        let mut style = self.style.clone();
        for parameter in self.keyframes.moving() {
            let own = parameter.read(&self.style);
            let knob = parameter.described().knob();
            let value = self.keyframes.settle(parameter, knob, &own, local);
            parameter.write(&mut style, value);
        }
        style
    }

    pub(crate) fn set_constant(&mut self, parameter: TextParameter, value: f32) {
        parameter.write(&mut self.style, value);
    }

    /// Анимированные ручки, которые сейчас на что-то влияют.
    pub fn animated_parameters(&self) -> impl Iterator<Item = TextParameter> {
        self.keyframes
            .iter()
            .map(|(parameter, _)| parameter)
            .filter(|parameter| {
                parameter
                    .layer()
                    .is_none_or(|layer| self.style.look.is_on(layer))
            })
    }

    /// Останавливает анимацию ручек на том, что видно в момент `local`.
    pub(crate) fn freeze_at(&mut self, local: Time) {
        self.style = self.style_at(local);
        self.keyframes = TextKeyframes::default();
    }

    /// Берёт оформление другого титра. Свои слова со своим видом остаются: у чужого текста
    /// они стоят в других местах.
    pub(crate) fn dress_like(&mut self, sample: &Self) {
        self.style = sample.style.clone();
        self.keyframes = sample.keyframes.clone();
    }
}

weighs!(TextPresentation {
    heap: [style, parts, keyframes, words],
    lists: [],
    plain: [kind],
    shared: [],
});

#[cfg(test)]
mod tests;
