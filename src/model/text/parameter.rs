//! Числовые ручки титра. Каждую можно анимировать.
use super::style::{TextInk, TextLayer, TextStyle};

/// Порядок — порядок показа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TextParameter {
    Size,
    LetterSpacing,
    LineSpacing,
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

/// Что показать рядом с числом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextUnitLabel {
    Pixels,
    Percent,
    Degrees,
}

impl TextParameter {
    pub const ALL: [Self; 20] = [
        Self::Size,
        Self::LetterSpacing,
        Self::LineSpacing,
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

    /// Подпись вне своего раздела: в списке ключей и на графике.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Size => "Text size",
            Self::LetterSpacing => "Letter spacing",
            Self::LineSpacing => "Line spacing",
            Self::FillOpacity => "Text opacity",
            Self::Blur => "Text blur",
            Self::GradientAngle => "Gradient angle",
            Self::OutlineWidth => "Outline width",
            Self::OutlineOpacity => "Outline opacity",
            Self::GlowRadius => "Glow radius",
            Self::GlowOpacity => "Glow opacity",
            Self::ShadowDistance => "Shadow distance",
            Self::ShadowAngle => "Shadow angle",
            Self::ShadowBlur => "Shadow blur",
            Self::ShadowOpacity => "Shadow opacity",
            Self::PlatePadding => "Background padding",
            Self::PlateRoundness => "Background roundness",
            Self::PlateOpacity => "Background opacity",
            Self::SpokenPadding => "Spoken word padding",
            Self::SpokenRoundness => "Spoken word roundness",
            Self::SpokenOpacity => "Spoken word opacity",
        }
    }

    /// Имя в файле проекта. Менять нельзя: старые проекты потеряют значение.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Size => "size",
            Self::LetterSpacing => "letter_spacing",
            Self::LineSpacing => "line_spacing",
            Self::FillOpacity => "fill_opacity",
            Self::Blur => "blur",
            Self::GradientAngle => "gradient_angle",
            Self::OutlineWidth => "outline_width",
            Self::OutlineOpacity => "outline_opacity",
            Self::GlowRadius => "glow_radius",
            Self::GlowOpacity => "glow_opacity",
            Self::ShadowDistance => "shadow_distance",
            Self::ShadowAngle => "shadow_angle",
            Self::ShadowBlur => "shadow_blur",
            Self::ShadowOpacity => "shadow_opacity",
            Self::PlatePadding => "plate_padding",
            Self::PlateRoundness => "plate_roundness",
            Self::PlateOpacity => "plate_opacity",
            Self::SpokenPadding => "spoken_padding",
            Self::SpokenRoundness => "spoken_roundness",
            Self::SpokenOpacity => "spoken_opacity",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|parameter| parameter.key() == key)
    }

    pub const fn unit(self) -> TextUnitLabel {
        match self {
            Self::Size => TextUnitLabel::Pixels,
            Self::GradientAngle | Self::ShadowAngle => TextUnitLabel::Degrees,
            _ => TextUnitLabel::Percent,
        }
    }

    /// Наименьшее и наибольшее значение.
    pub const fn limits(self) -> (f32, f32) {
        match self {
            Self::Size => (4.0, 2000.0),
            Self::LetterSpacing => (-20.0, 200.0),
            Self::LineSpacing => (40.0, 400.0),
            Self::GradientAngle | Self::ShadowAngle => (-360.0, 360.0),
            Self::OutlineWidth => (0.0, 50.0),
            Self::GlowRadius => (0.0, 300.0),
            Self::Blur
            | Self::ShadowDistance
            | Self::ShadowBlur
            | Self::PlatePadding
            | Self::SpokenPadding => (0.0, 200.0),
            Self::FillOpacity
            | Self::OutlineOpacity
            | Self::GlowOpacity
            | Self::ShadowOpacity
            | Self::PlateRoundness
            | Self::PlateOpacity
            | Self::SpokenRoundness
            | Self::SpokenOpacity => (0.0, 100.0),
        }
    }

    /// Часть оформления, без которой ручка ни на что не влияет.
    pub const fn layer(self) -> Option<TextLayer> {
        match self {
            Self::Size
            | Self::LetterSpacing
            | Self::LineSpacing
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
        let TextStyle { format, look } = style;
        Some(match self {
            Self::Size => &mut format.size,
            Self::LetterSpacing => &mut format.letter_spacing,
            Self::LineSpacing => &mut format.line_spacing,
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
        let (format, look) = (&style.format, &style.look);
        match self {
            Self::Size => format.size,
            Self::LetterSpacing => format.letter_spacing,
            Self::LineSpacing => format.line_spacing,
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
        let (least, most) = self.limits();
        let value = value.clamp(least, most);
        if let Some(ink) = self.ink() {
            let color = style.look.ink(ink).with_opacity(value);
            style.look.set_ink(ink, color);
        } else if let Some(place) = self.place(style) {
            *place = value;
        }
    }
}
