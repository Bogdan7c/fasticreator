//! Эффекты, переходы, таблицы цвета и папки правок.
use super::{
    Around, Wire,
    amounts::Plain,
    field,
    ids::{ClipRef, EffectRef, FolderRef, Key},
    knobs::KnobValues,
    mirror,
};
use crate::{fault::Fault, reasons};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use color::{Domain, Lut as ModelLut, LutInput as ModelInput, Profile, RawStage, Stage};
use document::{
    model::{
        creative::{
            EffectKind, EffectPlacement as ModelPlacement, FolderContent as ModelContent,
            FolderOrder as ModelOrder, UnknownEffect,
        },
        effect_name::EffectName as ModelName,
        lut::LutSettings,
        project::ShareTarget as ModelTarget,
        sound_nodes::known_effect,
    },
    project_file,
};
use effect_catalog::{
    Effect as Description, EffectFiles, Fingerprint, KnobValues as ModelValues, Settings, built_in,
};
use protocol::RefusalCode;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeMap, sync::Arc};

/// Эффект или переход вместе с положением ручек. Неназванные ручки стоят на заводских значениях.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["effect.unknown"]))]
pub enum Effect {
    /// Эффект каталога или проекта по имени.
    Named {
        name: Key,
        /// Отпечаток его кода. Не назван — эффект программы, а нет такого — любой с этим именем из проекта.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        print: Option<String>,
        #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        values: KnobValues,
        /// Значения ручек, которых в этой версии эффекта нет: вернётся прежняя версия — вернутся и они.
        #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        kept: KnobValues,
    },
    /// Эффект со своим кодом.
    Own {
        code: EffectCode,
        #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        values: KnobValues,
        #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        kept: KnobValues,
    },
    /// Таблица цвета.
    Lut {
        table: LutTable,
        #[serde(default, skip_serializing_if = "is_screen")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        input: LutInput,
        #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        values: KnobValues,
    },
    /// Эффект, которого в этой программе нет: он хранится, но не рисуется.
    Unknown {
        #[schemars(extend("x-content" = true))]
        provider: String,
        #[schemars(extend("x-content" = true))]
        name: String,
        #[serde(default, skip_serializing_if = "KnobValues::is_empty")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        values: KnobValues,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        code: Option<EffectCode>,
    },
}

/// Код эффекта: описание и шейдеры. Собирает и проверяет их сама программа.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-rights" = ["compile_shaders"]))]
#[schemars(extend("x-refusals" = ["effect.code_broken"]))]
#[schemars(extend("x-content" = true))]
pub struct EffectCode {
    /// Текст `effect.toml`.
    pub description: String,
    /// Тексты WGSL по именам файлов.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub shaders: BTreeMap<String, String>,
}

impl EffectCode {
    fn files(&self) -> EffectFiles {
        let shaders = self.shaders.iter();
        let shaders = shaders.map(|(name, text)| (name.as_str(), text.as_str()));
        EffectFiles::new(&self.description, shaders)
    }

    pub(crate) fn of(files: &EffectFiles) -> Self {
        let shaders = files.shaders.iter();
        Self {
            description: files.description.clone(),
            shaders: shaders
                .map(|(name, text)| (name.clone(), text.as_ref().to_owned()))
                .collect(),
        }
    }
}

impl Wire for EffectCode {
    type Model = Arc<Description>;

    fn read(self, _: &Around<'_>) -> Result<Arc<Description>, Fault> {
        let broken = |why: String| Fault::new(reasons::EFFECT_CODE_BROKEN).with("why", why);
        let effect = Description::from_files(self.files());
        let effect = effect.map_err(|error| broken(error.to_string()))?;
        // Звук считает сама программа: описания без шейдеров проект не хранит, и такой эффект потерялся бы.
        if effect.passes().is_empty() {
            return Err(broken("no passes".to_owned()));
        }
        Ok(Arc::new(effect))
    }

    fn write(model: &Arc<Description>) -> Self {
        Self::of(model.files())
    }
}

/// Описание по имени: у программы, а с отпечатком или когда у программы такого нет — у проекта.
fn described(
    name: &Key,
    print: Option<&str>,
    around: &Around<'_>,
) -> Result<Arc<Description>, Fault> {
    let unknown = || {
        let fault = Fault::with_code(RefusalCode::NotFound, reasons::EFFECT_UNKNOWN);
        fault.with("got", name.0.as_str())
    };
    let id = name.id().ok_or_else(unknown)?;
    let print = print
        .map(|text| {
            Fingerprint::parse(text).ok_or_else(|| Fault::unreadable("print").inside("print"))
        })
        .transpose()?;
    let fits = |effect: &Arc<Description>| print.is_none_or(|print| effect.fingerprint() == print);
    if let Some(effect) = known_effect(id).filter(|effect| fits(effect)) {
        return Ok(Arc::clone(effect));
    }
    let kinds = around.project.effect_kinds_everywhere();
    let mut own = kinds.filter_map(EffectKind::settings).map(Settings::effect);
    let found = own.find(|effect| effect.id() == id && fits(effect));
    found.cloned().ok_or_else(unknown)
}

/// Значения для эффекта. Ручка, которой у него нет, или значение не её вида — отказ: заводское молча скрыло бы опечатку.
fn checked(
    effect: &Description,
    values: KnobValues,
    kept: KnobValues,
    around: &Around<'_>,
) -> Result<ModelValues, Fault> {
    let values = field!(around, values, "values");
    let mut all = field!(around, kept, "kept");
    for (name, value) in values {
        let wrong = |reason| Fault::new(reason).inside(name.as_str()).inside("values");
        let knob = effect
            .knob(name)
            .ok_or_else(|| wrong(reasons::KNOB_UNKNOWN))?;
        if knob.accepted(&value).is_none() {
            return Err(wrong(reasons::KNOB_VALUE_WRONG));
        }
        all.insert(name, value);
    }
    Ok(all)
}

/// Значения ручек эффекта и отдельно то, что осталось от ручек, которых в этой его версии нет.
fn split(effect: &Description, values: &ModelValues) -> (KnobValues, KnobValues) {
    let values = values.clone().into_iter();
    let (known, kept): (ModelValues, ModelValues) =
        values.partition(|(name, _)| effect.knob(*name).is_some());
    (KnobValues::write(&known), KnobValues::write(&kept))
}

impl Wire for Effect {
    type Model = EffectKind;

    fn read(self, around: &Around<'_>) -> Result<EffectKind, Fault> {
        Ok(match self {
            Self::Named {
                name,
                print,
                values,
                kept,
            } => {
                let inside = |fault: Fault| fault.inside("named");
                let effect = described(&name, print.as_deref(), around).map_err(inside)?;
                let values = checked(&effect, values, kept, around).map_err(inside)?;
                EffectKind::Catalog(Settings::restored(effect, values))
            }
            Self::Own { code, values, kept } => {
                let inside = |fault: Fault| fault.inside("own");
                let effect = code.read(around);
                let effect = effect.map_err(|fault| inside(fault.inside("code")))?;
                let values = checked(&effect, values, kept, around).map_err(inside)?;
                EffectKind::Catalog(Settings::restored(effect, values))
            }
            Self::Lut {
                table,
                input,
                values,
            } => {
                let inside = |fault: Fault| fault.inside("lut");
                let table = table.read(around);
                let table = table.map_err(|fault| inside(fault.inside("table")))?;
                let input = input.read(around);
                let input = input.map_err(|fault| inside(fault.inside("input")))?;
                let values = checked(built_in::lut(), values, KnobValues::default(), around);
                EffectKind::Lut(LutSettings::restored(table, input, values.map_err(inside)?))
            }
            Self::Unknown {
                provider,
                name,
                values,
                code,
            } => {
                let inside = |fault: Fault| fault.inside("unknown");
                let values = values.read(around);
                let has_code = code.is_some();
                let opened = project_file::as_opened(UnknownEffect {
                    provider_id: provider,
                    kind_id: name,
                    values: values.map_err(|fault| inside(fault.inside("values")))?,
                    copy: code.map(|code| Arc::new(code.files())),
                });
                // Код чужого эффекта файл проекта не хранит: после открытия его бы не стало.
                if has_code && matches!(&opened, EffectKind::Unknown(own) if own.copy.is_none()) {
                    return Err(inside(Fault::new(reasons::FIELD_NOT_HERE).inside("code")));
                }
                opened
            }
        })
    }

    fn write(model: &EffectKind) -> Self {
        match model {
            EffectKind::Catalog(settings) => {
                let effect = settings.effect();
                let (values, kept) = split(effect, settings.values());
                let own = known_effect(effect.id());
                if own.is_some_and(|own| own.fingerprint() == effect.fingerprint()) {
                    return Self::Named {
                        name: Key::write(&effect.id()),
                        print: None,
                        values,
                        kept,
                    };
                }
                Self::Own {
                    code: EffectCode::of(effect.files()),
                    values,
                    kept,
                }
            }
            EffectKind::Lut(lut) => Self::Lut {
                table: LutTable::write(lut.table()),
                input: LutInput::write(&lut.input()),
                values: KnobValues::write(lut.settings().values()),
            },
            EffectKind::Unknown(effect) => Self::Unknown {
                provider: effect.provider_id.clone(),
                name: effect.kind_id.clone(),
                values: KnobValues::write(&effect.values),
                code: effect.copy.as_deref().map(EffectCode::of),
            },
        }
    }
}

/// Таблица цвета: числа целиком или отпечаток той, что в проекте уже есть.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["lut.broken", "lut.unknown"]))]
pub enum LutTable {
    /// Отпечаток таблицы проекта.
    Print(String),
    Numbers {
        #[schemars(extend("x-content" = true))]
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curve: Option<LutStage>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cube: Option<LutStage>,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LutStage {
    /// Узлов на сторону.
    pub side: u32,
    pub low: [Plain; 3],
    pub high: [Plain; 3],
    /// Цвета узлов: по три числа `f32` младшим байтом вперёд, в base64.
    #[schemars(extend("contentEncoding" = "base64"))]
    pub colors: String,
}

impl LutStage {
    fn of(stage: &Stage) -> Self {
        let numbers = stage.colors().iter().flatten();
        let bytes: Vec<u8> = numbers.flat_map(|number| number.to_le_bytes()).collect();
        Self {
            side: stage.side(),
            low: stage.domain().low.map(Plain),
            high: stage.domain().high.map(Plain),
            colors: STANDARD.encode(bytes),
        }
    }

    fn read(self, around: &Around<'_>) -> Result<RawStage, Fault> {
        let domain = Domain {
            low: field!(around, self.low, "low"),
            high: field!(around, self.high, "high"),
        };
        let colors = self.colors();
        let colors = colors.ok_or_else(|| Fault::new(reasons::LUT_BROKEN).inside("colors"))?;
        Ok(RawStage {
            side: self.side,
            domain,
            colors,
        })
    }

    fn colors(&self) -> Option<Vec<[f32; 3]>> {
        const NUMBER: usize = size_of::<f32>();
        let bytes = STANDARD.decode(&self.colors).ok()?;
        let (colors, rest) = bytes.as_chunks::<{ 3 * NUMBER }>();
        let color = |bytes: &[u8; 3 * NUMBER]| {
            std::array::from_fn(|channel| {
                let number = std::array::from_fn(|byte| bytes[channel * NUMBER + byte]);
                f32::from_le_bytes(number)
            })
        };
        rest.is_empty().then(|| colors.iter().map(color).collect())
    }
}

/// Имя таблицы в документе и на проводе: отпечаток её чисел.
pub(crate) fn lut_print(table: &ModelLut) -> String {
    format!("{:016x}", table.print())
}

impl Wire for LutTable {
    type Model = Arc<ModelLut>;

    fn read(self, around: &Around<'_>) -> Result<Arc<ModelLut>, Fault> {
        match self {
            Self::Print(print) => {
                let kinds = around.project.effect_kinds_everywhere();
                let mut tables = kinds.filter_map(|kind| match kind {
                    EffectKind::Lut(lut) => Some(lut.table()),
                    EffectKind::Catalog(_) | EffectKind::Unknown(_) => None,
                });
                let found = tables.find(|table| lut_print(table) == print);
                found.cloned().ok_or_else(|| {
                    Fault::with_code(RefusalCode::NotFound, reasons::LUT_UNKNOWN)
                        .with("got", print)
                        .inside("print")
                })
            }
            Self::Numbers { name, curve, cube } => {
                let broken = || Fault::new(reasons::LUT_BROKEN);
                let raw = |stage: Option<LutStage>, field: &str| {
                    let raw = stage.map(|stage| stage.read(around)).transpose();
                    raw.map_err(|fault| fault.inside(field).inside("numbers"))
                };
                let table = ModelLut::new(name, raw(curve, "curve")?, raw(cube, "cube")?);
                let table = table.map(Arc::new);
                table.map_err(|error| broken().with("why", error.to_string()).inside("numbers"))
            }
        }
    }

    fn write(model: &Arc<ModelLut>) -> Self {
        Self::Numbers {
            name: model.name().to_owned(),
            curve: model.curve().map(LutStage::of),
            cube: model.cube().map(LutStage::of),
        }
    }
}

/// Что получает таблица на вход: «screen» — картинку, какой её видно, или имя профиля камеры — свет, упакованный в её
/// Log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LutInput(pub String);

const SCREEN: &str = "screen";

impl Default for LutInput {
    fn default() -> Self {
        Self(SCREEN.to_owned())
    }
}

fn is_screen(input: &LutInput) -> bool {
    input.0 == SCREEN
}

/// Имена всех профилей для схемы и отказа.
pub(super) fn profile_keys() -> Vec<&'static str> {
    Profile::ALL.iter().map(|profile| profile.key()).collect()
}

pub(super) fn profile_of(key: &str) -> Result<Profile, Fault> {
    Profile::from_key(key).ok_or_else(|| {
        let fault = Fault::new(reasons::VALUE_UNKNOWN_NAME).with("got", key);
        fault.with("allowed", profile_keys())
    })
}

impl Wire for LutInput {
    type Model = ModelInput;

    fn read(self, _: &Around<'_>) -> Result<ModelInput, Fault> {
        if self.0 == SCREEN {
            return Ok(ModelInput::Screen);
        }
        profile_of(&self.0).map(ModelInput::Log)
    }

    fn write(model: &ModelInput) -> Self {
        match model {
            ModelInput::Screen => Self::default(),
            ModelInput::Log(profile) => Self(profile.key().to_owned()),
        }
    }
}

impl JsonSchema for LutInput {
    fn schema_name() -> Cow<'static, str> {
        "LutInput".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let mut names = vec![SCREEN];
        names.extend(profile_keys());
        json_schema!({
            "description": "Что таблица цвета получает на вход: картинка с экрана или Log камеры.",
            "type": "string", "enum": names, "default": SCREEN,
        })
    }
}

mirror! {
    /// Куда поставить правку. Место названо соседом: номера сдвигаются.
    #[derive(Default)]
    enum EffectPlacement = ModelPlacement {
        /// Самой первой, вне папок.
        First,
        /// Перед этой правкой и в той же папке, что она.
        Before(effect: EffectRef),
        /// Перед папкой, снаружи.
        BeforeFolder(folder: FolderRef),
        /// Последней внутри папки.
        LastIn(folder: FolderRef),
        /// Самой последней, вне папок.
        #[default]
        Last,
    }
}

/// Имя правки или папки: одна непустая строка.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
#[schemars(extend("x-refusals" = ["name.empty"]))]
pub struct EffectName(#[schemars(length(min = 1))] pub String);

impl Wire for EffectName {
    type Model = ModelName;

    fn read(self, _: &Around<'_>) -> Result<ModelName, Fault> {
        ModelName::new(&self.0).ok_or_else(|| Fault::new(reasons::NAME_EMPTY))
    }

    fn write(model: &ModelName) -> Self {
        Self(model.as_str().to_owned())
    }
}

mirror! {
    /// Как правки папки видят картинку.
    enum FolderOrder = ModelOrder {
        /// Каждая получает то, что сделала предыдущая.
        InOrder,
        /// Все получают одну и ту же картинку, а их изменения складываются.
        SideBySide,
    }
}

mirror! {
    /// Что положить в новую папку: пустых не бывает.
    enum FolderContent = ModelContent {
        Existing(effect: EffectRef),
        New(effect: Effect),
    }
}

mirror! {
    /// К чему относится общая правка.
    enum ShareTarget = ModelTarget {
        /// К этому клипу и ещё к названным.
        Clips(clips: Vec<ClipRef>),
        /// Ко всем клипам файла, из которого взят этот.
        Source,
    }
}
