//! Поля `effect.toml` как они записаны. Смысл проверяют соседние модули.
use property::description::KnobFields;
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

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum TargetField {
    #[default]
    Picture,
    Sound,
    /// Склейка двух клипов: эффект — переход.
    Cut,
}
