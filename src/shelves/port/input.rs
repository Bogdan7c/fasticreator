//! Входы действий и чтений полок. Схема для клиента выводится из этих же типов, поэтому обещанное и принятое не расходятся.
use crate::{
    effect_library::Snapshot,
    engine::ports::input::{field, no_names, read, schema_of},
    model::{project::Project, sound_nodes::known_effect, time::Time},
    personal_file::IfTaken,
    shelves::from_document::Content,
};
use effect_catalog::Effect;
use kernel::{Frozen, reasons};
use operations::wire::{
    Around, effects::EffectCode, keys::Easing, knobs::KnobValues, motions::MotionKind,
    text::TextStyle, time::Moment,
};
use property::Id;
use protocol::{ObjectId, Refusal, RefusalCode, ShelfName, Value, VariantId};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::Arc;

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ListInput {
    /// Какую полку перечислить. Без имени — какие полки есть и что они умеют.
    #[serde(default)]
    pub shelf: Option<ShelfName>,
    /// Только наборы этого эффекта.
    #[serde(default)]
    pub effect: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct GetInput {
    pub shelf: ShelfName,
    /// Имя вещи, как его дал shelf.list.
    pub name: String,
    /// Чей это набор. Нужен полке effect_presets, и только ей.
    #[serde(default)]
    pub effect: Option<String>,
}

/// Что делать, когда имя занято другой вещью. То же самое, что уже лежит, спором не считается.
#[derive(Debug, Clone, Copy, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(super) enum IfExists {
    #[default]
    Refuse,
    /// Заменить. Папки эффектов, таблиц и шрифтов этого не умеют: ответ будет «занято».
    Replace,
    /// Положить рядом под именем с номером: каким оно вышло, сказано в ответе.
    AddNumber,
}

impl From<IfExists> for IfTaken {
    fn from(choice: IfExists) -> Self {
        match choice {
            IfExists::Refuse => Self::Refuse,
            IfExists::Replace => Self::Replace,
            IfExists::AddNumber => Self::AddNumber,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct PutInput {
    pub shelf: ShelfName,
    /// Имя на полке. У эффекта это его постоянное имя: описание внутри получит такое же.
    pub name: String,
    /// Чей это набор. Нужен полке effect_presets, когда вещь прислали в content.
    #[serde(default)]
    pub effect: Option<String>,
    /// Сама вещь. Каким бывает содержимое, зависит от полки: набор — ручки и значения, плавность — как у ключа, стиль — вид титра с
    /// движениями, эффект — описание и шейдеры. Шаблон так не присылают: его берут из монтажа или файлом.
    #[serde(default)]
    #[schemars(schema_with = "content_schema")]
    pub content: Option<Value>,
    /// Взять вещь из монтажа: у клипа — стиль или шаблон, у правки, перехода или движения на краю — набор или код эффекта. Берётся
    /// подтверждённое. С from нужен и seen.
    #[serde(default)]
    pub from: Option<ObjectId>,
    /// Время в монтаже, где лежит from: у анимированного берут то, что видно в этот миг. Без него — начало клипа.
    #[serde(default)]
    pub at: Option<Moment>,
    #[serde(default = "main_variant")]
    pub variant: VariantId,
    #[serde(default)]
    pub if_exists: IfExists,
    /// Версия из shelf.list или shelf.get. С тех пор эту вещь меняли — отказ.
    #[serde(default)]
    pub expected: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RenameInput {
    pub shelf: ShelfName,
    pub name: String,
    /// Чей это набор. Нужен полке effect_presets, и только ей.
    #[serde(default)]
    pub effect: Option<String>,
    pub to: String,
    /// Версия из shelf.list или shelf.get.
    #[serde(default)]
    pub expected: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct RemoveInput {
    pub shelf: ShelfName,
    pub name: String,
    /// Чей это набор. Нужен полке effect_presets, и только ей.
    #[serde(default)]
    pub effect: Option<String>,
    /// Версия из shelf.list или shelf.get.
    #[serde(default)]
    pub expected: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ImportInput {
    pub shelf: ShelfName,
    /// Полный путь к файлу; у эффекта — к его папке.
    pub path: String,
    #[serde(default)]
    pub if_exists: IfExists,
    /// Версия из shelf.list или shelf.get.
    #[serde(default)]
    pub expected: Option<u64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ExportInput {
    pub shelf: ShelfName,
    /// Какую вещь. Либо имя, либо from.
    #[serde(default)]
    pub name: Option<String>,
    /// Эффект прямо из монтажа: правка, переход или движение на краю. Только для полки effects.
    #[serde(default)]
    pub from: Option<ObjectId>,
    #[serde(default = "main_variant")]
    pub variant: VariantId,
    /// Полный путь к папке, внутрь которой лечь.
    pub path: String,
}

/// Вид титра на полке: то же, что у [`TextTemplate`](operations::wire::text::TextTemplate), но имя у вещи отдельно.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct StyleContent {
    pub style: TextStyle,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motions: Vec<MotionKind>,
}

const fn main_variant() -> VariantId {
    VariantId(1)
}

fn content_schema(_: &mut SchemaGenerator) -> Schema {
    let schema = json!({
        "anyOf": [
            schema_of::<KnobValues>(),
            schema_of::<Easing>(),
            schema_of::<StyleContent>(),
            schema_of::<EffectCode>(),
            { "type": "null" },
        ],
    });
    Schema::try_from(schema).unwrap_or_default()
}

/// Вход разобрался, но так вместе эти поля не ходят.
pub(super) fn malformed(field: &str) -> Refusal {
    let refusal = Refusal::new(RefusalCode::Malformed).because(reasons::MESSAGE_MALFORMED);
    refusal.in_field(field)
}

/// Время в монтаже. Документа такому не нужно.
fn time(at: Option<Moment>, around: &Around<'_>) -> Result<Option<Time>, Refusal> {
    at.map(|at| field(at, around, "at")).transpose()
}

impl PutInput {
    /// Откуда и на какой миг брать.
    pub fn place(&self) -> Result<(ObjectId, Option<Time>), Refusal> {
        let from = self.from.clone().filter(|_| self.content.is_none());
        let from = from.ok_or_else(|| malformed("content"))?;
        let nothing = Project::new(Default::default());
        let (names, knowledge) = (no_names(), Default::default());
        let around = Around::new(&nothing, &names, &knowledge);
        Ok((from, time(self.at.clone(), &around)?))
    }

    /// Разбирает присланное. Опечатка в имени ручки или негодный код — отказ, а не вещь, которая потом не сработает.
    /// `montage` — где ещё искать эффект. `None` — в проект клиенту не заглянуть, и об эффектах из него он не узнаёт.
    pub fn content(&self, montage: Option<&Frozen>, own: &Snapshot) -> Result<Content, Refusal> {
        let sent = self.content.as_ref();
        let sent = sent.ok_or_else(|| malformed("content"))?;
        let (nothing, no_answers) = (Project::new(Default::default()), Default::default());
        let names = no_names();
        let around = match montage {
            Some(montage) => Around::new(&montage.document, &names, &montage.knowledge),
            None => Around::new(&nothing, &names, &no_answers),
        };
        // Для чужой полки присланное и разбирать незачем.
        if self.effect.is_some() != (self.shelf == ShelfName::EffectPresets) {
            return Err(malformed("effect"));
        }
        Ok(match self.shelf {
            ShelfName::EffectPresets => {
                let values: KnobValues = part(sent)?;
                let values = field(values, &around, "content")?;
                let effect = self.effect.as_deref().and_then(Id::new);
                let effect = effect.and_then(|id| described(id, montage, own));
                let effect = effect.ok_or_else(unknown_effect)?;
                check(&values, &effect)?;
                Content::Preset(values)
            }
            ShelfName::Curves => Content::Curve(field(part::<Easing>(sent)?, &around, "content")?),
            ShelfName::TitleStyles => {
                let StyleContent { style, motions } = part(sent)?;
                Content::Style {
                    style: field(style, &around, "content.style")?,
                    motions: field(motions, &around, "content.motions")?,
                }
            }
            ShelfName::Effects => {
                let code = field(part::<EffectCode>(sent)?, &around, "content")?;
                Content::Effect(code.files().clone())
            }
            _ => return Err(super::refusal(self.shelf, super::NotDone::Cannot)),
        })
    }
}

impl ExportInput {
    pub fn from(&self) -> Result<ObjectId, Refusal> {
        self.from.clone().ok_or_else(|| malformed("from"))
    }
}

fn part<T: serde::de::DeserializeOwned>(sent: &Value) -> Result<T, Refusal> {
    read(sent).map_err(|refusal| refusal.in_field("content"))
}

fn unknown_effect() -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotFound);
    let refusal = refusal.because(operations::reasons::EFFECT_UNKNOWN);
    refusal.in_field("effect")
}

/// Описание эффекта: встроенного, с полки человека или стоящего в монтаже.
fn described(id: Id, montage: Option<&Frozen>, own: &Snapshot) -> Option<Arc<Effect>> {
    let shelved = || {
        let mut all = own
            .effects
            .iter()
            .filter_map(|own| own.effect.as_ref().ok());
        all.find(|effect| effect.id() == id).cloned()
    };
    let placed = || {
        let kinds = montage?.document.effect_kinds_everywhere();
        let mut placed = kinds.filter_map(|kind| Some(kind.settings()?.effect()));
        placed.find(|effect| effect.id() == id).cloned()
    };
    known_effect(id).cloned().or_else(shelved).or_else(placed)
}

/// Есть ли у эффекта такие ручки и годятся ли им значения.
fn check(values: &effect_catalog::KnobValues, effect: &Effect) -> Result<(), Refusal> {
    for (name, value) in values {
        let wrong = |reason| {
            let refusal = Refusal::new(RefusalCode::Malformed).because(reason);
            refusal.in_field(format!("content.{}", name.as_str()))
        };
        let knob = effect.knob(*name);
        let knob = knob.ok_or_else(|| wrong(operations::reasons::KNOB_UNKNOWN))?;
        if knob.accepted(value).is_none() {
            return Err(wrong(operations::reasons::KNOB_VALUE_WRONG));
        }
    }
    Ok(())
}
