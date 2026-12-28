//! Какие части титра стали другими.
//!
//! Строка, отрезки со своим видом и времена слов держатся друг за друга, поэтому названы рядом, а остальное оформление
//! разложено на то, что меняют порознь: шрифт, размер, цвет, каждый слой.
use super::{TextFormat, TextLook, TextParameter, TextPresentation, TextStyle};
use crate::model::{
    difference::{Detail, Property},
    wanted::Wanted,
};

/// Под этим именем у клипа лежат ручки титра.
pub(crate) const TEXT: &str = "text";

/// Отрезки строки со своим видом: общее оформление на них опирается.
pub(crate) const PARTS: &str = "text.parts";
pub(crate) const WORDS: &str = "text.words";
/// Сама строка. Лежит она в содержимом клипа, а не здесь.
pub(crate) const LETTERS: &str = "text.string";
/// Титр это или субтитр.
pub(crate) const KIND: &str = "text.kind";

impl TextParameter {
    /// Часть оформления, к которой относится ручка.
    pub(crate) const fn field(self) -> &'static str {
        match self {
            Self::Size => "text.size",
            Self::LetterSpacing => "text.letter_spacing",
            Self::LineSpacing => "text.line_spacing",
            Self::Longest | Self::Smallest | Self::MostLines => "text.room",
            Self::Counted => "text.counter",
            // Прозрачность заливки — часть её цвета; то же и у слоёв.
            Self::FillOpacity => "text.fill",
            Self::Blur => "text.blur",
            Self::GradientAngle => "text.gradient",
            Self::OutlineWidth | Self::OutlineOpacity => "text.outline",
            Self::GlowRadius | Self::GlowOpacity => "text.glow",
            Self::ShadowDistance | Self::ShadowAngle | Self::ShadowBlur | Self::ShadowOpacity => {
                "text.shadow"
            }
            Self::PlatePadding | Self::PlateRoundness | Self::PlateOpacity => "text.plate",
            Self::SpokenPadding | Self::SpokenRoundness | Self::SpokenOpacity => "text.spoken",
        }
    }
}

impl TextPresentation {
    pub(crate) fn parts_since(&self, before: &Self) -> Vec<Property> {
        // Перечислены все поля: забытое новое поле не соберётся.
        let Self {
            kind,
            style,
            parts,
            keyframes,
            words,
        } = self;
        let own = [
            (*kind != before.kind, KIND),
            (*parts != before.parts, PARTS),
            (*words != before.words, WORDS),
        ];
        let own = own.into_iter().chain(style_since(style, &before.style));
        let own = own.filter_map(|(is_other, part)| is_other.then_some(Property::Field(part)));
        let keys = keyframes.curves_since(&before.keyframes, Detail::Writes, |parameter| {
            parameter.described().knob().id()
        });
        let keys = keys.into_iter().map(|key| key.of_part(TEXT));
        own.chain(keys).collect()
    }

    /// Берёт у `now` выбранные из этих частей.
    pub(crate) fn take_parts(&mut self, now: &Self, wanted: Wanted<'_>) {
        // Перечислены все поля: забытое новое поле не соберётся.
        let Self {
            kind,
            style,
            parts,
            keyframes,
            words,
        } = self;
        wanted.put(KIND, kind, &now.kind);
        wanted.put(PARTS, parts, &now.parts);
        wanted.put(WORDS, words, &now.words);
        take_style(style, &now.style, wanted);
        let of_text = |property: Property| wanted.has(property.of_part(TEXT));
        keyframes.take(
            &now.keyframes,
            |parameter| parameter.described().knob().id(),
            Wanted::of(&of_text),
        );
    }
}

fn take_style(own: &mut TextStyle, now: &TextStyle, wanted: Wanted<'_>) {
    let TextStyle {
        format,
        look,
        room,
        counter,
    } = own;
    let TextFormat {
        font,
        size,
        letter_spacing,
        line_spacing,
        alignment,
    } = format;
    let TextLook {
        color,
        gradient,
        blur,
        outline,
        glow,
        shadow,
        plate,
        spoken,
    } = look;
    wanted.put("text.room", room, &now.room);
    wanted.put("text.counter", counter, &now.counter);
    wanted.put("text.font", font, &now.format.font);
    wanted.put("text.size", size, &now.format.size);
    wanted.put(
        "text.letter_spacing",
        letter_spacing,
        &now.format.letter_spacing,
    );
    wanted.put("text.line_spacing", line_spacing, &now.format.line_spacing);
    wanted.put("text.alignment", alignment, &now.format.alignment);
    wanted.put("text.fill", color, &now.look.color);
    wanted.put("text.gradient", gradient, &now.look.gradient);
    wanted.put("text.blur", blur, &now.look.blur);
    wanted.put("text.outline", outline, &now.look.outline);
    wanted.put("text.glow", glow, &now.look.glow);
    wanted.put("text.shadow", shadow, &now.look.shadow);
    wanted.put("text.plate", plate, &now.look.plate);
    wanted.put("text.spoken", spoken, &now.look.spoken);
}

fn style_since(
    now: &TextStyle,
    before: &TextStyle,
) -> impl Iterator<Item = (bool, &'static str)> + use<> {
    let TextStyle {
        format,
        look,
        room,
        counter,
    } = now;
    let TextFormat {
        font,
        size,
        letter_spacing,
        line_spacing,
        alignment,
    } = format;
    let TextLook {
        color,
        gradient,
        blur,
        outline,
        glow,
        shadow,
        plate,
        spoken,
    } = look;
    let (was, had) = (&before.format, &before.look);
    [
        (*room != before.room, "text.room"),
        (*counter != before.counter, "text.counter"),
        (*font != was.font, "text.font"),
        (*size != was.size, "text.size"),
        (*letter_spacing != was.letter_spacing, "text.letter_spacing"),
        (*line_spacing != was.line_spacing, "text.line_spacing"),
        (*alignment != was.alignment, "text.alignment"),
        (*color != had.color, "text.fill"),
        (*gradient != had.gradient, "text.gradient"),
        (*blur != had.blur, "text.blur"),
        (*outline != had.outline, "text.outline"),
        (*glow != had.glow, "text.glow"),
        (*shadow != had.shadow, "text.shadow"),
        (*plate != had.plate, "text.plate"),
        (*spoken != had.spoken, "text.spoken"),
    ]
    .into_iter()
}
