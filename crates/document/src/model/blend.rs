//! Режимы наложения клипа на то, что лежит под ним.

/// Порядок — порядок показа: обычный, темнее, светлее, контрастнее, сравнение.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlendMode {
    #[default]
    Normal,
    Darken,
    Multiply,
    ColorBurn,
    Lighten,
    Screen,
    Add,
    ColorDodge,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
}

essence::essence! {
    enum BlendMode {
        Normal, Darken, Multiply, ColorBurn, Lighten, Screen, Add, ColorDodge, Overlay, SoftLight,
        HardLight, Difference,
    }
}

impl BlendMode {
    /// Режимы по смыслу: в списке между группами стоит черта.
    pub const GROUPS: [&'static [Self]; 5] = [
        &[Self::Normal],
        &[Self::Darken, Self::Multiply, Self::ColorBurn],
        &[Self::Lighten, Self::Screen, Self::Add, Self::ColorDodge],
        &[Self::Overlay, Self::SoftLight, Self::HardLight],
        &[Self::Difference],
    ];

    pub fn all() -> impl Iterator<Item = Self> {
        Self::GROUPS.into_iter().flatten().copied()
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Darken => "Darken",
            Self::Multiply => "Multiply",
            Self::ColorBurn => "Color burn",
            Self::Lighten => "Lighten",
            Self::Screen => "Screen",
            Self::Add => "Add",
            Self::ColorDodge => "Color dodge",
            Self::Overlay => "Overlay",
            Self::SoftLight => "Soft light",
            Self::HardLight => "Hard light",
            Self::Difference => "Difference",
        }
    }

    /// Имя в файле проекта. Менять нельзя: старые проекты потеряют режим.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Darken => "darken",
            Self::Multiply => "multiply",
            Self::ColorBurn => "color_burn",
            Self::Lighten => "lighten",
            Self::Screen => "screen",
            Self::Add => "add",
            Self::ColorDodge => "color_dodge",
            Self::Overlay => "overlay",
            Self::SoftLight => "soft_light",
            Self::HardLight => "hard_light",
            Self::Difference => "difference",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::all().find(|mode| mode.key() == key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_is_listed_once_and_has_its_own_name() {
        let keys: std::collections::BTreeSet<_> = BlendMode::all().map(BlendMode::key).collect();
        assert_eq!((keys.len(), BlendMode::all().count()), (12, 12));
        assert!(BlendMode::all().all(|mode| BlendMode::from_key(mode.key()) == Some(mode)));
        assert_eq!(BlendMode::from_key("from the future"), None);
    }
}
