//! Правки титра. Каждая — одна команда редактора и один шаг отмены.
use super::{
    Overflow, PartStyle, PlateShape, SpokenShape, TextAlignment, TextColor, TextInk, TextLayer,
    TextParameter, TextPresentation, TextTemplate, counter::TextCounter, text_edit,
};
use crate::model::pivot::PivotSpot;
use std::ops::Range;

/// Что поменять в начертании.
#[derive(Debug, Clone, PartialEq)]
pub enum FontChange {
    Family(String),
    Weight(u16),
    Italic(bool),
}

/// Байты строки титра.
pub type TextRange = Range<usize>;

#[derive(Debug, Clone, PartialEq)]
pub enum TextEdit {
    /// Новый текст целиком; слова со своим видом находят своё место сами.
    Write(String),
    /// Замена отрезка: набор прямо в плеере точно знает, что изменилось.
    Replace {
        range: TextRange,
        with: String,
    },
    Font(FontChange),
    Values(Vec<(TextParameter, f32)>),
    Ink {
        ink: TextInk,
        color: TextColor,
    },
    Switch {
        layer: TextLayer,
        on: bool,
    },
    Align(TextAlignment),
    /// Вести число в тексте от этого значения. `None` — число стоит, как написано.
    Count(Option<f64>),
    /// Что делать со слишком длинной строкой.
    Overflow(Overflow),
    /// За какую точку держать текст. `None` — по выравниванию.
    Hold(Option<PivotSpot>),
    Plate(PlateShape),
    /// Как выделять слово, которое сейчас звучит.
    Spoken(SpokenShape),
    /// Начертание отрезка.
    PartFont {
        range: TextRange,
        change: FontChange,
    },
    /// Размер отрезка в процентах общего.
    PartSize {
        range: TextRange,
        percent: f32,
    },
    PartColor {
        range: TextRange,
        color: TextColor,
    },
    /// Отрезок снова выглядит как весь титр.
    ResetPart {
        range: TextRange,
    },
    /// Готовый или сохранённый вид; размер и выравнивание остаются свои. Движения вида берёт клип.
    Dress(Box<TextTemplate>),
}

/// Почему титр не изменился.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEditError {
    /// Отрезок не лежит внутри текста или режет букву.
    WrongRange,
    NotFiniteValue,
}

impl TextEdit {
    /// Относится ли правка к буквам именно этого титра, а не к его виду целиком.
    pub const fn is_about_letters(&self) -> bool {
        self.changes_letters()
            || matches!(
                self,
                Self::PartFont { .. }
                    | Self::PartSize { .. }
                    | Self::PartColor { .. }
                    | Self::ResetPart { .. }
            )
    }

    /// Меняет ли правка сами буквы.
    pub const fn changes_letters(&self) -> bool {
        matches!(self, Self::Write(_) | Self::Replace { .. })
    }
}

/// Пределы размера отрезка, проценты.
pub const PART_SIZE_LIMITS: (f32, f32) = (10.0, 500.0);

impl TextPresentation {
    /// Применяет правку к тексту `text` и его оформлению. При ошибке ничего не меняется.
    pub(crate) fn edit(&mut self, text: &mut String, edit: TextEdit) -> Result<(), TextEditError> {
        match edit {
            TextEdit::Write(next) => {
                let (removed, inserted) = text_edit(text, &next);
                self.parts.follow_edit(removed.clone(), inserted);
                self.words.follow_edit(removed, inserted);
                *text = next;
            }
            TextEdit::Replace { range, with } => {
                check(text, &range)?;
                self.parts.follow_edit(range.clone(), with.len());
                self.words.follow_edit(range.clone(), with.len());
                text.replace_range(range, &with);
            }
            TextEdit::Font(change) => {
                let font = &mut self.style.format.font;
                match change {
                    FontChange::Family(family) => font.family = family,
                    FontChange::Weight(weight) => font.weight = weight,
                    FontChange::Italic(italic) => font.italic = italic,
                }
            }
            TextEdit::Values(values) => {
                if values.iter().any(|(_, value)| !value.is_finite()) {
                    return Err(TextEditError::NotFiniteValue);
                }
                for (parameter, value) in values {
                    parameter.write(&mut self.style, value);
                }
            }
            TextEdit::Ink { ink, color } => self.style.look.set_ink(ink, color),
            TextEdit::Switch { layer, on } => self.style.look.switch(layer, on),
            TextEdit::Align(alignment) => self.style.format.alignment = alignment,
            TextEdit::Count(from) => {
                if from.is_some_and(|from| !from.is_finite()) {
                    return Err(TextEditError::NotFiniteValue);
                }
                let counter = &mut self.style.counter;
                counter.enabled = from.is_some();
                counter.from = from.unwrap_or(counter.from);
                if from.is_none() {
                    counter.done = TextCounter::default().done;
                }
            }
            TextEdit::Overflow(overflow) => self.style.room.overflow = overflow,
            TextEdit::Hold(spot) => self.style.room.hold = spot,
            TextEdit::Plate(shape) => self.style.look.plate.shape = shape,
            TextEdit::Spoken(shape) => self.style.look.spoken.shape = shape,
            TextEdit::PartFont { range, change } => {
                self.restyle(text, range, |part| match &change {
                    FontChange::Family(family) => part.family = Some(family.clone()),
                    FontChange::Weight(weight) => part.weight = Some(*weight),
                    FontChange::Italic(italic) => part.italic = Some(*italic),
                })?;
            }
            TextEdit::PartSize { range, percent } => {
                if !percent.is_finite() {
                    return Err(TextEditError::NotFiniteValue);
                }
                let (least, most) = PART_SIZE_LIMITS;
                let size = Some(percent.clamp(least, most));
                self.restyle(text, range, |part| part.size = size)?;
            }
            TextEdit::PartColor { range, color } => {
                self.restyle(text, range, |part| part.color = Some(color))?;
            }
            TextEdit::ResetPart { range } => {
                self.restyle(text, range, |part| *part = PartStyle::default())?;
            }
            TextEdit::Dress(template) => self.wear(&template),
        }
        Ok(())
    }

    /// Меняет вид отрезка и забывает отличия, которых больше нет.
    fn restyle(
        &mut self,
        text: &str,
        range: TextRange,
        change: impl Fn(&mut PartStyle),
    ) -> Result<(), TextEditError> {
        check(text, &range)?;
        let common = &self.style.format.font;
        let color = self.style.look.color;
        self.parts.restyle(range, |part| {
            change(part);
            // Совпало с общим видом — значит, это уже не отличие: дальше отрезок меняется
            // вместе со всем титром.
            part.family.take_if(|family| *family == common.family);
            part.weight.take_if(|weight| *weight == common.weight);
            part.italic.take_if(|italic| *italic == common.italic);
            part.size.take_if(|size| *size == 100.0);
            part.color.take_if(|own| *own == color);
        });
        Ok(())
    }
}

fn check(text: &str, range: &TextRange) -> Result<(), TextEditError> {
    // `get` отвечает `None` и за границами текста, и посреди буквы.
    text.get(range.clone())
        .map(|_| ())
        .ok_or(TextEditError::WrongRange)
}
