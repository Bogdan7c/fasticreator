//! Кто ведёт ручку: другая ручка, звук или формула.
use super::{
    Around, Wire,
    amounts::{Percent, Plain},
    field, is_default,
    keys::{KnobAddress, KnobKey, KnobRef, PathKey, Repeat, no_shift, track_of},
    knobs::KnobValue,
    mirror,
    motions::Ear,
    time::Shift,
};
use crate::fault::Fault;
use document::model::{
    ids::ClipId,
    keyframe::KeyframeParameter,
    lead::{
        FormulaLink as ModelLink, KeptKeys, KeptMotion as ModelKept, KnobAddress as ModelAddress,
        Lead as ModelLead, LeadFormula, LeadSource as ModelSource,
    },
};
use formula::{Kind, Repeats};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// Связь ручки с тем, кто её ведёт.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Lead {
    pub from: LeadSource,
    /// Что делать со своим значением ручки. Не названо — ведущая решает всё.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub way: LeadWay,
    /// Как пересчитать значение. Не названо — так, как предложил бы редактор: ход одной ручки ложится на ход другой.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: Option<LeadScale>,
    /// Выключенная связь помнит настройки, но ручку не ведёт.
    #[serde(default = "on", skip_serializing_if = "is_on")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub is_on: bool,
}

pub(super) const fn on() -> bool {
    true
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "так зовёт serde")]
pub(super) const fn is_on(is_on: &bool) -> bool {
    *is_on
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum LeadSource {
    /// Другая ручка. Клип с ней могли разрезать: тогда здесь все его куски.
    Knob {
        pieces: Vec<KnobAddress>,
        /// Насколько эта ручка отстаёт от ведущей. Отрицательное — опережает.
        #[serde(default = "no_shift", skip_serializing_if = "is_no_shift")]
        #[schemars(skip_serializing_if = "crate::wire::always_named")]
        delay: Shift,
    },
    /// Громкость звука: от нуля до единицы.
    Sound(Ear),
    Formula(Box<Formula>),
}

fn is_no_shift(shift: &Shift) -> bool {
    *shift == no_shift()
}

mirror! {
    /// Что делать со своим значением ручки.
    #[derive(Copy, Default)]
    enum LeadWay = document::model::lead::LeadWay {
        /// Ведущая решает всё.
        #[default]
        Instead,
        /// Движение ведущей прибавляется к своему значению.
        OnTop,
    }
}

mirror! {
    /// Как значение ведущей становится значением этой ручки.
    enum LeadScale = document::model::lead::LeadScale {
        /// Пока ведущая идёт от первого числа `from` ко второму, эта идёт от первого числа `to` ко второму. Единицы у
        /// ручек могут быть разными.
        Numbers { from: [Plain; 2], to: [Plain; 2] },
        /// Место в кадре: какая доля чужого пути.
        Place { share: Percent },
        /// То же значение: цвет, вариант, переключатель.
        Copy,
    }
}

/// Формула ручки. Неназванное редактор подберёт сам: ссылки — по именам в тексте, вид ответа — по самой ручке,
/// зерно — своё у каждой ручки.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Formula {
    #[schemars(extend("x-content" = true))]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub links: Option<Vec<FormulaLink>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gives: Option<ValueKind>,
    /// От него зависит всё случайное.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<u32>,
    /// Версия языка формул. Не названа — нынешняя.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<u32>,
    /// Движение, которое было у ручки до того, как формулу превратили в ключи.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Box<KeptMotion>>,
}

/// Ручка, на которую формула ссылается по имени.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FormulaLink {
    #[schemars(extend("x-content" = true))]
    pub name: String,
    pub kind: ValueKind,
    /// Куски ведущей ручки. Пусто — её удалили.
    pub pieces: Vec<KnobAddress>,
}

/// Вид значения: флаг, число или столько чисел сразу.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    Flag,
    Number,
    Vector2,
    Vector3,
    Vector4,
}

impl Wire for ValueKind {
    type Model = Kind;

    fn read(self, _: &Around<'_>) -> Result<Kind, Fault> {
        Ok(match self {
            Self::Flag => Kind::Flag,
            Self::Number => Kind::Number,
            Self::Vector2 => Kind::Vector(2),
            Self::Vector3 => Kind::Vector(3),
            Self::Vector4 => Kind::Vector(4),
        })
    }

    fn write(model: &Kind) -> Self {
        match model {
            Kind::Flag => Self::Flag,
            Kind::Number => Self::Number,
            Kind::Vector(2) => Self::Vector2,
            Kind::Vector(3) => Self::Vector3,
            Kind::Vector(_) => Self::Vector4,
        }
    }
}

/// Прежнее движение ручки: её значение и ключи.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["key.outside_clip", "key.place_taken", "time.negative"]))]
pub struct KeptMotion {
    pub own: KnobValue,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<KnobKey>,
    /// Ключи места: у них есть изгиб. Вместе с `keys` не бывают.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<PathKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<Repeat>,
}

impl Wire for KeptMotion {
    type Model = ModelKept;

    fn read(self, around: &Around<'_>) -> Result<ModelKept, Fault> {
        let own = field!(around, self.own, "own");
        let keys = if self.path.is_empty() {
            KeptKeys::Knob(track_of("keys", self.keys, self.repeat, around)?)
        } else {
            KeptKeys::Path(track_of("path", self.path, self.repeat, around)?)
        };
        Ok(ModelKept { own, keys })
    }

    fn write(model: &ModelKept) -> Self {
        let own = KnobValue::write(&model.own);
        match &model.keys {
            KeptKeys::Knob(track) => Self {
                own,
                keys: track.keys().iter().map(KnobKey::write).collect(),
                path: Vec::new(),
                repeat: Wire::write(&track.repeat()),
            },
            KeptKeys::Path(track) => Self {
                own,
                keys: Vec::new(),
                path: track.keys().iter().map(PathKey::write).collect(),
                repeat: Wire::write(&track.repeat()),
            },
        }
    }
}

impl Wire for FormulaLink {
    type Model = ModelLink;

    fn read(self, around: &Around<'_>) -> Result<ModelLink, Fault> {
        Ok(ModelLink {
            name: self.name,
            kind: self.kind.read(around)?,
            pieces: field!(around, self.pieces, "pieces"),
        })
    }

    fn write(model: &ModelLink) -> Self {
        let ModelLink { name, kind, pieces } = model;
        Self {
            name: name.clone(),
            kind: ValueKind::write(kind),
            pieces: Wire::write(pieces),
        }
    }
}

impl Wire for Formula {
    type Model = LeadFormula;

    fn read(self, around: &Around<'_>) -> Result<LeadFormula, Fault> {
        let links = field!(around, self.links.unwrap_or_default(), "links");
        let gives = self.gives.unwrap_or(ValueKind::Number).read(around)?;
        let seed = self.seed.unwrap_or_default();
        let formula = match self.language {
            Some(version) => LeadFormula::restored(self.text, version, seed, gives, links),
            None => LeadFormula::new(self.text, seed, gives, links),
        };
        let before = field!(around, self.before, "before");
        Ok(formula.with_before(before.map(|before| Arc::new(*before))))
    }

    fn write(model: &LeadFormula) -> Self {
        Self {
            text: model.text().to_owned(),
            links: Some(model.links().iter().map(FormulaLink::write).collect()),
            gives: Some(ValueKind::write(&model.gives())),
            seed: Some(model.seed()),
            language: Some(model.version()),
            before: model.before().map(|kept| Box::new(KeptMotion::write(kept))),
        }
    }
}

impl LeadSource {
    fn read(self, around: &Around<'_>) -> Result<ModelSource, Fault> {
        match self {
            Self::Knob { pieces, delay } => {
                let inside = |fault: Fault| fault.inside("knob");
                let pieces = pieces.read(around);
                let pieces = pieces.map_err(|fault| inside(fault.inside("pieces")))?;
                let delay = delay.read(around);
                let delay = delay.map_err(|fault| inside(fault.inside("delay")))?;
                Ok(ModelSource::Knob { pieces, delay })
            }
            Self::Sound(ear) => {
                let ear = ear.read(around).map_err(|fault| fault.inside("sound"))?;
                Ok(ModelSource::Sound(ear))
            }
            Self::Formula(formula) => {
                let formula = formula.read(around);
                let formula = formula.map_err(|fault| fault.inside("formula"))?;
                Ok(ModelSource::Formula(formula))
            }
        }
    }
}

impl Wire for Lead {
    type Model = ModelLead;

    fn read(self, around: &Around<'_>) -> Result<ModelLead, Fault> {
        let source = self.from.read(around);
        let source = source.map_err(|fault| fault.inside("from"))?;
        let scale = field!(around, self.scale, "scale");
        let way = field!(around, self.way, "way");
        // Без названного пересчёта значение берётся как есть; для двух ручек его уже подобрал `complete`.
        let scale = scale.unwrap_or(document::model::lead::LeadScale::Copy);
        let mut lead = ModelLead::new(source, way, scale);
        lead.is_on = self.is_on;
        Ok(lead)
    }

    fn write(model: &ModelLead) -> Self {
        Self {
            from: match &model.source {
                ModelSource::Knob { pieces, delay } => LeadSource::Knob {
                    pieces: Wire::write(pieces),
                    delay: Shift::write(delay),
                },
                ModelSource::Sound(ear) => LeadSource::Sound(Ear::write(ear)),
                ModelSource::Formula(formula) => LeadSource::Formula(Wire::write(formula)),
            },
            way: LeadWay::write(&model.way),
            scale: Some(LeadScale::write(&model.scale)),
            is_on: model.is_on,
        }
    }
}

impl Lead {
    /// Дописывает то, чего клиент не назвал, — так, как это предложил бы редактор для этой ручки этого клипа.
    pub(crate) fn completed(
        mut self,
        clip: ClipId,
        knob: &KnobRef,
        around: &Around<'_>,
    ) -> Result<Self, Fault> {
        let knob = knob.clone().read(around)?;
        let reader = ModelAddress { clip, knob };
        match &mut self.from {
            LeadSource::Formula(formula) => formula.complete(reader, around)?,
            LeadSource::Knob { pieces, .. } if self.scale.is_none() => {
                // Непонятное имя ведущей назовёт сам разбор: вместе с полем, где она лежит.
                let source = pieces.first().and_then(|own| own.clone().read(around).ok());
                let usual = source.and_then(|source| around.project.usual_lead(source, reader));
                self.scale = usual.map(|lead| LeadScale::write(&lead.scale));
            }
            LeadSource::Knob { .. } | LeadSource::Sound(_) => {}
        }
        Ok(self)
    }
}

impl Formula {
    fn complete(&mut self, reader: ModelAddress, around: &Around<'_>) -> Result<(), Fault> {
        let Some(usual) = around.project.usual_formula(reader) else {
            // Такую ручку формулой не записать: об этом скажет сам документ.
            return Ok(());
        };
        self.gives.get_or_insert(ValueKind::write(&usual.gives()));
        self.seed.get_or_insert(usual.seed());
        if self.links.is_none() {
            let links = around.project.links_by_name(reader, &self.text, &[]);
            self.links = Some(links.iter().map(FormulaLink::write).collect());
        }
        Ok(())
    }
}

/// Свой ли ответ у каждой копии клипа: это свойство самой ручки, и на провод оно не едет.
pub(crate) fn standing(lead: ModelLead, knob: KeyframeParameter) -> ModelLead {
    if knob.repeats() == Repeats::Once {
        return lead;
    }
    let ModelSource::Formula(formula) = lead.source else {
        return lead;
    };
    let formula = formula.standing(knob.repeats());
    let mut standing = ModelLead::by_formula(formula);
    (standing.way, standing.scale, standing.is_on) = (lead.way, lead.scale, lead.is_on);
    standing
}
