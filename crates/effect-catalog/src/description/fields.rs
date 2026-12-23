//! Поля `effect.toml` как они записаны. Смысл проверяют соседние модули.
use serde::Deserialize;
use std::collections::BTreeMap;
use toml::{Spanned, Value};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct EffectFields {
    pub format_version: u32,
    pub id: String,
    pub name: String,
    pub about: String,
    pub category: String,
    #[serde(default)]
    pub applies_to: TargetField,
    #[serde(default)]
    pub tags: Vec<String>,
    pub version: Option<String>,
    pub author: Option<String>,
    pub license: Option<String>,
    #[serde(default, rename = "knob")]
    pub knobs: Vec<Spanned<KnobFields>>,
    #[serde(default, rename = "pass")]
    pub passes: Vec<Spanned<PassFields>>,
    #[serde(default)]
    pub tile: TileFields,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(super) struct TileFields {
    #[serde(default)]
    pub scene: SceneField,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    /// Показать слева картинку без эффекта.
    #[serde(default)]
    pub compare: bool,
    /// На какой доле пути показать переход.
    pub progress: Option<f64>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub(super) enum SceneField {
    #[default]
    Landscape,
    GreenScreen,
    Grain,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PassFields {
    pub id: Option<String>,
    /// Что за работа: `draw` или, в будущем, `compute`.
    pub stage: Option<String>,
    pub shader: String,
    pub over: Option<String>,
    pub canvas: Option<CanvasField>,
    #[serde(default)]
    pub with: Vec<String>,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
    #[serde(default)]
    pub when: BTreeMap<String, Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
pub(super) enum CanvasField {
    Share(f64),
    Within { knob: String, most: f64 },
}

/// Поля ручек всех видов сразу: какие из них уместны, зависит от `type`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct KnobFields {
    pub id: String,
    pub name: String,
    pub about: String,
    #[serde(rename = "type")]
    pub kind: String,
    /// Вкладка, на которой стоит ручка.
    pub page: Option<String>,
    pub group: Option<String>,
    pub default: Option<Value>,
    pub slider: Option<[f64; 2]>,
    pub limits: Option<[f64; 2]>,
    pub step: Option<f64>,
    pub unit: Option<UnitField>,
    pub options: Option<Vec<OptionFields>>,
    pub space: Option<SpaceField>,
    pub opacity: Option<bool>,
    /// Столбцы и строки сетки.
    pub size: Option<[usize; 2]>,
    pub course: Option<CourseField>,
    /// Цвета концов ползунка.
    pub colors: Option<[String; 2]>,
    /// Что отложено у кривой слева направо.
    pub axis: Option<AxisField>,
    /// Имя графика: кривые с одним именем рисуются вместе.
    pub graph: Option<String>,
    /// Цвет линии кривой.
    pub color: Option<String>,
    pub scope: Option<ScopeField>,
    pub animate: Option<AnimateField>,
    #[serde(default)]
    pub show_when: BTreeMap<String, Vec<Value>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OptionFields {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum TargetField {
    #[default]
    Picture,
    Sound,
    /// Склейка двух клипов: эффект — переход.
    Cut,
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
