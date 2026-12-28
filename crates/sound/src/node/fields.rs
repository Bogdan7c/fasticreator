//! Поля `node.toml` как они записаны. Смысл проверяет `description`.
use property::description::KnobFields;
use serde::Deserialize;
use toml::Spanned;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NodeFields {
    pub format_version: u32,
    pub id: String,
    pub version: u32,
    pub name: String,
    pub about: String,
    pub author: Option<String>,
    pub license: Option<String>,
    pub kind: KindField,
    pub over: OverField,
    pub on_silence: SilenceField,
    #[serde(default)]
    pub latency: Option<ExtentField>,
    #[serde(default)]
    pub lookahead: Option<LengthField>,
    #[serde(default)]
    pub warm_up: Option<ExtentField>,
    #[serde(default)]
    pub tail: Option<ExtentField>,
    /// Ручки в герцах, у которых шейдеру нужна накопленная фаза.
    #[serde(default)]
    pub accumulate: Vec<String>,
    pub channels: Option<[u16; 2]>,
    pub rates: Option<[u32; 2]>,
    pub longest_block: Option<u32>,
    #[serde(default, rename = "input")]
    pub inputs: Vec<Spanned<InputFields>>,
    pub hits: Option<HitFields>,
    pub notes: Option<NoteFields>,
    #[serde(default, rename = "memory")]
    pub memories: Vec<Spanned<MemoryFields>>,
    #[serde(default, rename = "knob")]
    pub knobs: Vec<Spanned<KnobFields>>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum KindField {
    Generator,
    Effect,
    Mixer,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum OverField {
    Frames,
    Channels,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum SilenceField {
    Runs,
    Sleeps,
}

/// Ровно одно из полей и, если нужно, добавка `plus`.
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExtentField {
    pub frames: Option<u32>,
    pub seconds: Option<f64>,
    pub knob: Option<String>,
    pub repeats: Option<RepeatsField>,
    /// Ручка: за сколько секунд звук падает на 60 дБ.
    pub fades: Option<String>,
    pub plus: Option<Box<ExtentField>>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RepeatsField {
    pub every: String,
    pub share: String,
}

/// Ровно одно из полей.
#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LengthField {
    pub frames: Option<u32>,
    pub seconds: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct InputFields {
    pub id: String,
    #[serde(default)]
    pub optional: bool,
    #[serde(default)]
    pub history: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HitFields {
    pub reach: ExtentField,
    pub most: u32,
    pub fade: Option<LengthField>,
    #[serde(default)]
    pub keeps: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct NoteFields {
    pub reach: ExtentField,
    #[serde(default)]
    pub reach_from: ReachFromField,
    #[serde(default)]
    pub octave: i8,
    pub most: u32,
    pub fade: Option<LengthField>,
    #[serde(default)]
    pub keeps: Vec<String>,
    #[serde(default)]
    pub expression: Vec<Spanned<KnobFields>>,
}

#[derive(Clone, Copy, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum ReachFromField {
    #[default]
    Release,
    Start,
}

/// Кроме имени и `lanes` — ровно одно из полей.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct MemoryFields {
    pub id: String,
    pub frames: Option<u32>,
    pub seconds: Option<f64>,
    pub knob: Option<String>,
    pub cells: Option<u32>,
    pub lanes: Option<u32>,
}
