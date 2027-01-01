//! Числовые ручки титра. Каждую можно анимировать. Описания — `knobs/title.toml`.
use super::style::{TextInk, TextLayer, TextStyle};
use crate::model::knobs::{self, Number};

/// Порядок — порядок показа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TextParameter {
    Size,
    LetterSpacing,
    LineSpacing,
    Longest,
    Smallest,
    MostLines,
    Counted,
    FillOpacity,
    Blur,
    GradientAngle,
    OutlineWidth,
    OutlineOpacity,
    GlowRadius,
    GlowOpacity,
    ShadowDistance,
    ShadowAngle,
    ShadowBlur,
    ShadowOpacity,
    PlatePadding,
    PlateRoundness,
    PlateOpacity,
    SpokenPadding,
    SpokenRoundness,
    SpokenOpacity,
}

essence::essence! {
    enum TextParameter {
        Size, LetterSpacing, LineSpacing, Longest, Smallest, MostLines, Counted, FillOpacity, Blur,
        GradientAngle, OutlineWidth, OutlineOpacity, GlowRadius, GlowOpacity, ShadowDistance,
        ShadowAngle, ShadowBlur, ShadowOpacity, PlatePadding, PlateRoundness, PlateOpacity,
        SpokenPadding, SpokenRoundness, SpokenOpacity,
    }
}

impl TextParameter {
    pub const ALL: [Self; 24] = [
        Self::Size,
        Self::LetterSpacing,
        Self::LineSpacing,
        Self::Longest,
        Self::Smallest,
        Self::MostLines,
        Self::Counted,
        Self::FillOpacity,
        Self::Blur,
        Self::GradientAngle,
        Self::OutlineWidth,
        Self::OutlineOpacity,
        Self::GlowRadius,
        Self::GlowOpacity,
        Self::ShadowDistance,
        Self::ShadowAngle,
        Self::ShadowBlur,
        Self::ShadowOpacity,
        Self::PlatePadding,
        Self::PlateRoundness,
        Self::PlateOpacity,
        Self::SpokenPadding,
        Self::SpokenRoundness,
        Self::SpokenOpacity,
    ];

    /// Название, единица, ход ползунка и пределы. Название — для списка ключей и графика: внутри
    /// своего раздела ручка подписана короче.
    pub fn described(self) -> &'static Number {
        &knobs::TITLE[self as usize]
    }

    /// Имя в файле проекта.
    pub fn key(self) -> &'static str {
        self.described().key()
    }

    /// Ручка с таким постоянным именем.
    pub(crate) fn from_id(id: property::Id) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|parameter| parameter.described().knob().id() == id)
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|parameter| parameter.key() == key)
    }

    /// Часть оформления, без которой ручка ни на что не влияет.
    pub const fn layer(self) -> Option<TextLayer> {
        match self {
            Self::Size
            | Self::LetterSpacing
            | Self::LineSpacing
            | Self::Longest
            | Self::Smallest
            | Self::MostLines
            | Self::Counted
            | Self::FillOpacity
            | Self::Blur => None,
            Self::GradientAngle => Some(TextLayer::Gradient),
            Self::OutlineWidth | Self::OutlineOpacity => Some(TextLayer::Outline),
            Self::GlowRadius | Self::GlowOpacity => Some(TextLayer::Glow),
            Self::ShadowDistance | Self::ShadowAngle | Self::ShadowBlur | Self::ShadowOpacity => {
                Some(TextLayer::Shadow)
            }
            Self::PlatePadding | Self::PlateRoundness | Self::PlateOpacity => {
                Some(TextLayer::Plate)
            }
            Self::SpokenPadding | Self::SpokenRoundness | Self::SpokenOpacity => {
                Some(TextLayer::Spoken)
            }
        }
    }

    /// Цвет, прозрачностью которого управляет ручка.
    const fn ink(self) -> Option<TextInk> {
        match self {
            Self::FillOpacity => Some(TextInk::Fill),
            Self::OutlineOpacity => Some(TextInk::Layer(TextLayer::Outline)),
            Self::GlowOpacity => Some(TextInk::Layer(TextLayer::Glow)),
            Self::ShadowOpacity => Some(TextInk::Layer(TextLayer::Shadow)),
            Self::PlateOpacity => Some(TextInk::Layer(TextLayer::Plate)),
            Self::SpokenOpacity => Some(TextInk::Layer(TextLayer::Spoken)),
            _ => None,
        }
    }

    fn place(self, style: &mut TextStyle) -> Option<&mut f32> {
        let TextStyle {
            format,
            look,
            room,
            counter,
        } = style;
        Some(match self {
            Self::Size => &mut format.size,
            Self::LetterSpacing => &mut format.letter_spacing,
            Self::LineSpacing => &mut format.line_spacing,
            Self::Longest => &mut room.longest,
            Self::Smallest => &mut room.smallest,
            Self::MostLines => &mut room.most_lines,
            Self::Counted => &mut counter.done,
            Self::Blur => &mut look.blur,
            Self::GradientAngle => &mut look.gradient.angle,
            Self::OutlineWidth => &mut look.outline.width,
            Self::GlowRadius => &mut look.glow.radius,
            Self::ShadowDistance => &mut look.shadow.distance,
            Self::ShadowAngle => &mut look.shadow.angle,
            Self::ShadowBlur => &mut look.shadow.blur,
            Self::PlatePadding => &mut look.plate.padding,
            Self::PlateRoundness => &mut look.plate.roundness,
            Self::SpokenPadding => &mut look.spoken.padding,
            Self::SpokenRoundness => &mut look.spoken.roundness,
            Self::FillOpacity
            | Self::OutlineOpacity
            | Self::GlowOpacity
            | Self::ShadowOpacity
            | Self::PlateOpacity
            | Self::SpokenOpacity => return None,
        })
    }

    pub fn read(self, style: &TextStyle) -> f32 {
        let TextStyle {
            format,
            look,
            room,
            counter,
        } = style;
        match self {
            Self::Size => format.size,
            Self::LetterSpacing => format.letter_spacing,
            Self::LineSpacing => format.line_spacing,
            Self::Longest => room.longest,
            Self::Smallest => room.smallest,
            Self::MostLines => room.most_lines,
            Self::Counted => counter.done,
            Self::Blur => look.blur,
            Self::GradientAngle => look.gradient.angle,
            Self::OutlineWidth => look.outline.width,
            Self::GlowRadius => look.glow.radius,
            Self::ShadowDistance => look.shadow.distance,
            Self::ShadowAngle => look.shadow.angle,
            Self::ShadowBlur => look.shadow.blur,
            Self::PlatePadding => look.plate.padding,
            Self::PlateRoundness => look.plate.roundness,
            Self::SpokenPadding => look.spoken.padding,
            Self::SpokenRoundness => look.spoken.roundness,
            Self::FillOpacity => look.color.opacity(),
            Self::OutlineOpacity => look.outline.color.opacity(),
            Self::GlowOpacity => look.glow.color.opacity(),
            Self::ShadowOpacity => look.shadow.color.opacity(),
            Self::PlateOpacity => look.plate.color.opacity(),
            Self::SpokenOpacity => look.spoken.color.opacity(),
        }
    }

    /// Записывает значение, прижимая его к допустимым пределам.
    pub fn write(self, style: &mut TextStyle, value: f32) {
        let value = self.described().limits().clamp(value);
        if let Some(ink) = self.ink() {
            let color = style.look.ink(ink).with_opacity(value);
            style.look.set_ink(ink, color);
        } else if let Some(place) = self.place(style) {
            *place = value;
        }
    }
}
