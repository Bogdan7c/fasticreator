//! Где стоят буквы титра. Проценты кегля и кадра становятся здесь пикселями проекта — и для замера, и для картинки.
use super::letter_memory::{Letters, letters_of};
use crate::model::{
    mask::MaskVector,
    project::{Clip, ClipContent, LaidArea},
    settings::FrameSize,
    text::{self, Overflow, TextEdit, TextKind, TextParts, TextPresentation, TextStyle},
    time::Time,
};
use lettering::{Fonts, Rect, Typeset};
use measure::title::{
    Digits, Setting, TextAlignment, TextFont, TextPlacement, TextRoom, Wording, WordingPart,
};
use std::borrow::Cow;

/// Слова титра такими, какими их получает набор.
pub fn wording_of<'a>(
    text: &'a str,
    presentation: &TextPresentation,
    style: &TextStyle,
) -> Wording<'a> {
    Wording {
        text,
        font: Cow::Owned(font_of(&style.format.font)),
        parts: parts_of(presentation.parts(), style),
        alignment: match style.format.alignment {
            text::TextAlignment::Left => TextAlignment::Left,
            text::TextAlignment::Center => TextAlignment::Center,
            text::TextAlignment::Right => TextAlignment::Right,
        },
        placement: match presentation.kind() {
            TextKind::Title => TextPlacement::Held(style.held_spot().share().map(f64::from)),
            TextKind::Subtitle { .. } => TextPlacement::Bottom,
        },
        // Меряют и рисуют одинаково: у бегущего числа все цифры одной ширины.
        digits: if style.counter.enabled {
            Digits::Even
        } else {
            Digits::AsDrawn
        },
    }
}

/// Отрезки со своим видом букв, по порядку [`TextParts::as_slice`].
pub fn parts_of(parts: &TextParts, style: &TextStyle) -> Vec<WordingPart<'static>> {
    let parts = parts.as_slice().iter().map(|part| WordingPart {
        range: part.range.clone(),
        font: Cow::Owned(font_of(&part.style.font(&style.format.font))),
        size_ratio: part.style.size.map_or(1.0, percent),
    });
    parts.collect()
}

/// Размеры, с которыми титр набирают.
pub fn setting_of(style: &TextStyle) -> Setting {
    let format = &style.format;
    Setting {
        size: f64::from(format.size),
        room: room_of(style.room),
        letter_spacing: percent(format.letter_spacing),
        line_spacing: percent(format.line_spacing),
    }
}

fn font_of(font: &text::TextFont) -> TextFont {
    TextFont {
        family: font.family.clone(),
        weight: font.weight,
        italic: font.italic,
    }
}

/// Доли кадра и кегля вместо процентов.
fn room_of(room: text::TextRoom) -> TextRoom {
    let width = percent(room.longest);
    match room.overflow {
        Overflow::Wrap => TextRoom::Wrap { width },
        Overflow::Shrink => TextRoom::Shrink {
            width,
            least: percent(room.smallest),
            lines: room.most_lines.round() as usize,
        },
        Overflow::Free => TextRoom::Free,
    }
}

fn percent(value: f32) -> f64 {
    f64::from(value) / 100.0
}

/// Буквы титра в кадре проекта и левый верхний угол их полосы. Их ставит тот же набор, что рисует
/// кадр, поэтому курсор набора в просмотре стоит точно у своей буквы.
pub fn letters_on_frame(
    text: &str,
    presentation: &TextPresentation,
    style: &TextStyle,
    frame: FrameSize,
) -> (Typeset, [f64; 2]) {
    let sides = [frame.width(), frame.height()].map(f64::from);
    let wording = wording_of(text, presentation, style);
    let set = Fonts::shared().typeset(&wording.block(&setting_of(style), sides));
    let origin = wording.placement.origin(wording.alignment, &set, sides);
    (set, origin)
}

/// Где стоят буквы титра, пока его ручки не тронуты: от середины кадра, как считает [`LaidArea`].
/// `None` — букв нет.
pub fn letters_area(clip: &Clip, at: Time, frame: FrameSize) -> Option<LaidArea> {
    measured(clip, at, frame, |letters| letters.bounds)
}

/// То же без хвостов под строкой: от верха заглавных до опорной линии. По этому месту плашка держит
/// отступы.
pub(super) fn letters_box(clip: &Clip, at: Time, frame: FrameSize) -> Option<LaidArea> {
    measured(clip, at, frame, |letters| letters.letter_box)
}

/// Ширина самого длинного слова титра, если его ничто не теснит. `None` — букв нет.
pub fn widest_word(clip: &Clip, at: Time, frame: FrameSize) -> Option<f32> {
    let ClipContent::Text { text } = clip.content() else {
        return None;
    };
    let presentation = clip.text_presentation()?;
    let mut style = presentation.style_at(clip.local_time(at));
    style.room.overflow = Overflow::Free;
    // Каждое слово на своей строке. Длина текста прежняя: слова со своим видом остаются на местах.
    let words = text.replace(' ', "\n");
    let letters = letters_of(&words, presentation, &style, frame);
    letters.bounds.map(|bounds| bounds.width())
}

/// Ширина написанного в титре, если его ничто не теснит, в точках кадра. `None` — букв нет.
pub fn words_width(clip: &Clip, frame: FrameSize) -> Option<f32> {
    let area = letters_area(clip, clip.start(), frame)?;
    Some(area.size.x)
}

/// Во сколько раз ужмутся слова `text` на месте титра `clip`. Единица — помещаются как есть.
pub fn squeeze_of(text: &str, clip: &Clip, frame: FrameSize) -> f32 {
    let (ClipContent::Text { text: known }, Some(presentation)) =
        (clip.content(), clip.text_presentation())
    else {
        return 1.0;
    };
    // Отрезки со своим видом размечены по прежним словам. Их места в новых находит та же правка, что и при наборе.
    let (mut words, mut dressed) = (known.clone(), presentation.clone());
    if dressed
        .edit(&mut words, TextEdit::Write(text.to_owned()))
        .is_err()
    {
        return 1.0;
    }
    let style = dressed.style_at(Time::ZERO);
    letters_of(&words, &dressed, &style, frame).scale
}

fn measured(
    clip: &Clip,
    at: Time,
    frame: FrameSize,
    pick: impl Fn(&Letters) -> Option<Rect>,
) -> Option<LaidArea> {
    let ClipContent::Text { text } = clip.content() else {
        return None;
    };
    let presentation = clip.text_presentation()?;
    let style = presentation.style_at(clip.local_time(at));
    let letters = letters_of(text, presentation, &style, frame);
    let bounds = pick(&letters)?;
    let [left, top] = letters.origin;
    let middle = |from: f32, to: f32| (from + to) / 2.0;
    // Полосу набора движок ставит от угла кадра.
    let half = MaskVector::new(frame.width() as f32, frame.height() as f32).times(0.5);
    let origin = MaskVector::new(left as f32, top as f32).minus(half);
    let center = MaskVector::new(
        middle(bounds.left, bounds.right),
        middle(bounds.top, bounds.bottom),
    );
    Some(LaidArea {
        center: origin.plus(center),
        size: MaskVector::new(bounds.right - bounds.left, bounds.bottom - bounds.top),
    })
}

/// На сколько правка вида `edit` сдвинет середину букв, если клип останется, где стоит. Субтитры стоят у
/// нижнего края кадра, и правка обязана двигать их сама.
pub fn letters_shift(clip: &Clip, at: Time, frame: FrameSize, edit: TextEdit) -> MaskVector {
    let (ClipContent::Text { text }, Some(before)) = (clip.content(), clip.text_presentation())
    else {
        return MaskVector::ZERO;
    };
    let (mut words, mut after) = (text.clone(), before.clone());
    if clip.is_caption() || after.edit(&mut words, edit).is_err() {
        return MaskVector::ZERO;
    }
    let middle = |text: &str, presentation: &TextPresentation| {
        let style = presentation.style_at(clip.local_time(at));
        let (set, [left, top]) = letters_on_frame(text, presentation, &style, frame);
        let bounds = set.bounds()?;
        Some(MaskVector::new(
            left as f32 + (bounds.left + bounds.right) / 2.0,
            top as f32 + (bounds.top + bounds.bottom) / 2.0,
        ))
    };
    match (middle(text, before), middle(&words, &after)) {
        (Some(before), Some(after)) => after.minus(before),
        // Букв нет: двигать нечего.
        _ => MaskVector::ZERO,
    }
}
