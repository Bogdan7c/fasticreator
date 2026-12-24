//! Поля ручки в том виде, в каком они записаны. Смысл проверяют соседние модули.
use serde::Deserialize;
use std::collections::BTreeMap;
use toml::Value;

/// Поля ручек всех видов сразу, как они записаны: какие из них уместны, зависит от `type`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KnobFields {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) about: String,
    #[serde(rename = "type")]
    pub(super) kind: String,
    /// Вкладка, на которой стоит ручка.
    pub(super) page: Option<String>,
    pub(super) group: Option<String>,
    pub(super) default: Option<Value>,
    pub(super) slider: Option<[f64; 2]>,
    pub(super) limits: Option<[f64; 2]>,
    pub(super) step: Option<f64>,
    pub(super) unit: Option<UnitField>,
    pub(super) options: Option<Vec<OptionFields>>,
    pub(super) space: Option<SpaceField>,
    pub(super) opacity: Option<bool>,
    /// Столбцы и строки сетки.
    pub(super) size: Option<[usize; 2]>,
    pub(super) course: Option<CourseField>,
    /// Цвета концов ползунка.
    pub(super) colors: Option<[String; 2]>,
    /// Что отложено у кривой слева направо.
    pub(super) axis: Option<AxisField>,
    /// Имя графика: кривые с одним именем рисуются вместе.
    pub(super) graph: Option<String>,
    /// Цвет линии кривой.
    pub(super) color: Option<String>,
    pub(super) scope: Option<ScopeField>,
    pub(super) animate: Option<AnimateField>,
    #[serde(default)]
    pub(super) show_when: BTreeMap<String, Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OptionFields {
    pub(super) id: String,
    pub(super) name: String,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum UnitField {
    Percent,
    Pixels,
    Degrees,
    Seconds,
    Decibels,
    Hertz,
    Ratio,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum SpaceField {
    Light,
    Grade,
    Screen,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum CourseField {
    Steady,
    Peak,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum AxisField {
    Tone,
    Hue,
    Saturation,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ScopeField {
    Waveform,
    Parade,
    Vectorscope,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum AnimateField {
    Smooth,
    Step,
    Never,
}
