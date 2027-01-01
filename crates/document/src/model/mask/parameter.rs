//! Числовые ручки маски: у какой фигуры какие есть и их значения. Описания — `knobs/mask.toml`.
use super::{MaskOwner, MaskShape};
use crate::model::knobs::{self, Number};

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

essence::essence! {
    enum MaskParameter {
        PositionX, PositionY, Width, Height, Scale, Rotation, Roundness, Path, Hue, HueWidth,
        SaturationFrom, SaturationTo, BrightnessFrom, BrightnessTo, Softness, CalmEdge, CleanColor,
        Feather, Expansion, Opacity,
    }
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

    /// Название, единица, ход ползунка и пределы.
    pub fn described(self) -> &'static Number {
        &knobs::MASK[self as usize]
    }

    /// Имя в файле проекта.
    pub fn key(self) -> &'static str {
        self.described().key()
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|parameter| parameter.key() == key)
    }

    pub fn clamp(self, value: f32) -> f32 {
        self.described().limits().clamp(value)
    }
}

/// Значения всех ручек сразу; место в наборе — порядок [`MaskParameter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaskValues([f32; MaskParameter::ALL.len()]);

impl Default for MaskValues {
    fn default() -> Self {
        let knobs = &*knobs::MASK;
        Self(MaskParameter::ALL.map(|parameter| knobs[parameter as usize].number().default()))
    }
}

/// Названы только тронутые ручки: новая ручка масок прежних отпечатков не меняет.
impl essence::Essence for MaskValues {
    fn tell(&self, words: &mut essence::Words<'_>) {
        let usual = Self::default();
        words.open();
        for parameter in MaskParameter::ALL {
            let value = self.get(parameter);
            if value != usual.get(parameter) {
                words.field(parameter.key(), &value);
            }
        }
        words.close();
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
