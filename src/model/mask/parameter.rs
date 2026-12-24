//! Числовые ручки маски: имена, пределы и значения.
use super::{MaskOwner, MaskShape};

/// Дуга, в которую попадает любой оттенок.
pub const WHOLE_CIRCLE: f32 = 360.0;

/// Порядок — порядок показа.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MaskParameter {
    PositionX,
    PositionY,
    Width,
    Height,
    /// Размер контура: у него нет ширины и высоты, а расти он должен уметь.
    Scale,
    Rotation,
    Roundness,
    /// Форма контура целиком. Число — порядковый номер позы, сами позы хранит маска.
    Path,
    /// Середина дуги оттенков, в градусах от красного.
    Hue,
    /// Ширина дуги: полный круг пропускает и серое.
    HueWidth,
    SaturationFrom,
    SaturationTo,
    BrightnessFrom,
    BrightnessTo,
    /// Насколько плавно маска по цвету отпускает соседние цвета.
    Softness,
    /// Насколько гасить дрожание края вырезанного предмета между кадрами.
    CalmEdge,
    /// Насколько убирать с края вырезанного предмета цвет старого фона.
    CleanColor,
    Feather,
    Expansion,
    Opacity,
}

/// Что показать рядом с числом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskUnit {
    Pixels,
    Percent,
    Degrees,
}

impl MaskParameter {
    pub const ALL: [Self; 20] = [
        Self::PositionX,
        Self::PositionY,
        Self::Width,
        Self::Height,
        Self::Scale,
        Self::Rotation,
        Self::Roundness,
        Self::Path,
        Self::Hue,
        Self::HueWidth,
        Self::SaturationFrom,
        Self::SaturationTo,
        Self::BrightnessFrom,
        Self::BrightnessTo,
        Self::Softness,
        Self::CalmEdge,
        Self::CleanColor,
        Self::Feather,
        Self::Expansion,
        Self::Opacity,
    ];

    /// Есть ли такая ручка у фигуры.
    pub const fn belongs_to(self, shape: MaskShape) -> bool {
        match self {
            Self::Feather | Self::Opacity => true,
            Self::PositionX | Self::PositionY | Self::Rotation => shape.has_place(),
            // У маски по цвету нет края, который можно отодвинуть.
            Self::Expansion => !matches!(shape, MaskShape::Color),
            Self::Width | Self::Height => {
                matches!(shape, MaskShape::Ellipse | MaskShape::Rectangle)
            }
            Self::Roundness => matches!(shape, MaskShape::Rectangle),
            Self::Scale | Self::Path => matches!(shape, MaskShape::Contour),
            Self::CalmEdge | Self::CleanColor => matches!(shape, MaskShape::Object),
            Self::Hue
            | Self::HueWidth
            | Self::SaturationFrom
            | Self::SaturationTo
            | Self::BrightnessFrom
            | Self::BrightnessTo
            | Self::Softness => matches!(shape, MaskShape::Color),
        }
    }

    /// Делает ли ручка что-нибудь у маски этого владельца.
    pub const fn works_for(self, owner: MaskOwner) -> bool {
        match self {
            // Эффект меняет картинку на месте: старый фон под ним остаётся, и чистить край не от чего.
            Self::CleanColor => matches!(owner, MaskOwner::Clip),
            _ => true,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::PositionX => "Mask X",
            Self::PositionY => "Mask Y",
            Self::Width => "Width",
            Self::Height => "Height",
            Self::Scale => "Mask scale",
            Self::Rotation => "Mask angle",
            Self::Roundness => "Roundness",
            Self::Path => "Path",
            Self::Hue => "Hue",
            Self::HueWidth => "Hue range",
            Self::SaturationFrom => "Min saturation",
            Self::SaturationTo => "Max saturation",
            Self::BrightnessFrom => "Darkest",
            Self::BrightnessTo => "Brightest",
            Self::Softness => "Softness",
            Self::CalmEdge => "Calm edge",
            Self::CleanColor => "Clean color",
            Self::Feather => "Feather",
            Self::Expansion => "Expansion",
            Self::Opacity => "Mask strength",
        }
    }

    /// Имя в файле проекта. Менять нельзя: старые проекты потеряют значение.
    pub const fn key(self) -> &'static str {
        match self {
            Self::PositionX => "position_x",
            Self::PositionY => "position_y",
            Self::Width => "width",
            Self::Height => "height",
            Self::Scale => "scale",
            Self::Rotation => "rotation",
            Self::Roundness => "roundness",
            Self::Path => "path",
            Self::Hue => "hue",
            Self::HueWidth => "hue_width",
            Self::SaturationFrom => "saturation_from",
            Self::SaturationTo => "saturation_to",
            Self::BrightnessFrom => "brightness_from",
            Self::BrightnessTo => "brightness_to",
            Self::Softness => "softness",
            Self::CalmEdge => "calm_edge",
            Self::CleanColor => "clean_color",
            Self::Feather => "feather",
            Self::Expansion => "expansion",
            Self::Opacity => "opacity",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|parameter| parameter.key() == key)
    }

    pub const fn unit(self) -> MaskUnit {
        match self {
            Self::Scale
            | Self::Roundness
            | Self::Opacity
            | Self::SaturationFrom
            | Self::SaturationTo
            | Self::BrightnessFrom
            | Self::BrightnessTo
            | Self::Softness
            | Self::CalmEdge
            | Self::CleanColor => MaskUnit::Percent,
            Self::Rotation | Self::Hue | Self::HueWidth => MaskUnit::Degrees,
            Self::PositionX
            | Self::PositionY
            | Self::Width
            | Self::Height
            | Self::Path
            | Self::Feather
            | Self::Expansion => MaskUnit::Pixels,
        }
    }

    /// Пределы значения. Границы щедрые: маска вправе уходить далеко за кадр.
    pub const fn limits(self) -> (f32, f32) {
        match self {
            Self::PositionX | Self::PositionY => (-20_000.0, 20_000.0),
            Self::Width | Self::Height => (1.0, 40_000.0),
            Self::Scale => (1.0, 1_000.0),
            Self::Rotation => (-3_600.0, 3_600.0),
            Self::Roundness
            | Self::Opacity
            | Self::SaturationFrom
            | Self::SaturationTo
            | Self::BrightnessFrom
            | Self::BrightnessTo
            | Self::Softness
            | Self::CalmEdge
            | Self::CleanColor => (0.0, 100.0),
            // Анимация вправе идти через красный: круг продолжается в обе стороны.
            Self::Hue => (-360.0, 720.0),
            Self::HueWidth => (0.0, WHOLE_CIRCLE),
            Self::Path => (0.0, f32::MAX),
            Self::Feather => (0.0, 2_000.0),
            Self::Expansion => (-2_000.0, 2_000.0),
        }
    }

    pub fn clamp(self, value: f32) -> f32 {
        let (min, max) = self.limits();
        value.clamp(min, max)
    }

    const fn default_value(self) -> f32 {
        match self {
            Self::Scale
            | Self::Opacity
            | Self::SaturationTo
            | Self::BrightnessTo
            | Self::CalmEdge
            | Self::CleanColor => 100.0,
            Self::HueWidth => WHOLE_CIRCLE,
            Self::Softness => 20.0,
            Self::Width | Self::Height => 400.0,
            Self::PositionX
            | Self::PositionY
            | Self::Rotation
            | Self::Roundness
            | Self::Path
            | Self::Hue
            | Self::SaturationFrom
            | Self::BrightnessFrom
            | Self::Feather
            | Self::Expansion => 0.0,
        }
    }
}

/// Значения всех ручек сразу; место в наборе — порядок [`MaskParameter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaskValues([f32; MaskParameter::ALL.len()]);

impl Default for MaskValues {
    fn default() -> Self {
        Self(MaskParameter::ALL.map(MaskParameter::default_value))
    }
}

impl MaskValues {
    pub const fn get(&self, parameter: MaskParameter) -> f32 {
        self.0[parameter as usize]
    }

    /// Ставит значение в пределах ручки. Не число оставляет прежнее.
    #[must_use]
    pub fn with(mut self, parameter: MaskParameter, value: f32) -> Self {
        if value.is_finite() {
            self.0[parameter as usize] = parameter.clamp(value);
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_parameter_has_its_own_place_and_name() {
        let mut values = MaskValues::default();
        for (index, parameter) in MaskParameter::ALL.into_iter().enumerate() {
            values = values.with(parameter, 20.0 + index as f32);
            assert_eq!(MaskParameter::from_key(parameter.key()), Some(parameter));
        }
        for (index, parameter) in MaskParameter::ALL.into_iter().enumerate() {
            assert_eq!(values.get(parameter), 20.0 + index as f32, "{parameter:?}");
        }
    }

    #[test]
    fn values_stay_within_the_limits() {
        let values = MaskValues::default()
            .with(MaskParameter::Width, -5.0)
            .with(MaskParameter::Opacity, 300.0)
            .with(MaskParameter::Feather, f32::NAN);
        assert_eq!(values.get(MaskParameter::Width), 1.0);
        assert_eq!(values.get(MaskParameter::Opacity), 100.0);
        assert_eq!(values.get(MaskParameter::Feather), 0.0);
    }
}
