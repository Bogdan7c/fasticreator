//! Эффект: описание, ручки и проходы.
use crate::{EffectFiles, Fingerprint, Machine, Pass, Tile};
use property::{Id, Knob, KnobValue, Visibility};

/// Имя ручки, которая есть у каждого эффекта картинки.
pub(crate) const MIX: &str = "mix";

/// Имя ручки, которая есть у каждого перехода: по этой кривой он идёт от начала к концу.
pub(crate) const PACE: &str = "pace";

/// Эффект: описание, ручки и проходы.
#[derive(Debug, Clone)]
pub struct Effect {
    pub(crate) id: Id,
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) category: String,
    pub(crate) role: Role,
    pub(crate) target: EffectTarget,
    pub(crate) tags: Vec<String>,
    pub(crate) version: Option<String>,
    pub(crate) author: Option<String>,
    pub(crate) license: Option<String>,
    pub(crate) knobs: Vec<Knob>,
    pub(crate) passes: Vec<Pass>,
    pub(crate) machine: Option<Machine>,
    pub(crate) tile: Tile,
    pub(crate) fingerprint: Fingerprint,
    pub(crate) files: EffectFiles,
}

impl PartialEq for Effect {
    fn eq(&self, other: &Self) -> bool {
        self.fingerprint == other.fingerprint
    }
}

/// Отпечаток эффекта снят со всего его описания и со всех шейдеров, поэтому остальных полей не называют.
impl essence::Essence for Effect {
    fn tell(&self, words: &mut essence::Words<'_>) {
        words.open();
        words.field("id", &self.id);
        words.field("fingerprint", &self.fingerprint);
        words.close();
    }
}

impl Effect {
    pub const fn id(&self) -> Id {
        self.id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Что эффект делает, одной-двумя фразами.
    pub fn about(&self) -> &str {
        &self.about
    }

    pub fn category(&self) -> &str {
        &self.category
    }

    pub const fn role(&self) -> Role {
        self.role
    }

    pub const fn target(&self) -> EffectTarget {
        self.target
    }

    pub fn tags(&self) -> &[String] {
        &self.tags
    }

    /// Номер для людей. Одинаковые ли это эффекты, по нему судить нельзя.
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    pub fn author(&self) -> Option<&str> {
        self.author.as_deref()
    }

    pub fn license(&self) -> Option<&str> {
        self.license.as_deref()
    }

    /// Ручки в порядке показа.
    pub fn knobs(&self) -> &[Knob] {
        &self.knobs
    }

    pub fn knob(&self, id: Id) -> Option<&Knob> {
        self.knobs.iter().find(|knob| knob.id() == id)
    }

    /// Ручка, которую шейдер получает в поле `field` своей структуры `Params`.
    pub fn knob_of_field(&self, field: &str) -> Option<&Knob> {
        // Общие ручки применяет рендер: примени их ещё и шейдер, эффект ослаб бы дважды.
        let is_own = |knob: &&Knob| !matches!(knob.id().as_str(), MIX | PACE);
        let mut knobs = self.knobs.iter().filter(is_own);
        knobs.find(|knob| knob.field() == field)
    }

    /// Проходы по порядку. У эффектов звука и у таблицы цвета их нет.
    pub fn passes(&self) -> &[Pass] {
        &self.passes
    }

    /// Свой расчёт и память. `None` — эффект прошлого не помнит.
    pub const fn machine(&self) -> Option<&Machine> {
        self.machine.as_ref()
    }

    pub const fn fingerprint(&self) -> Fingerprint {
        self.fingerprint
    }

    /// Файлы, из которых эффект прочитан.
    pub const fn files(&self) -> &EffectFiles {
        &self.files
    }

    /// Нужна ли сейчас ручка: видна сама и видно то, от чего она зависит. Значение скрытой ручки
    /// при этом никуда не девается.
    pub fn is_shown(&self, knob: &Knob, value_of: &impl Fn(&Knob) -> KnobValue) -> bool {
        self.holds(knob.shown_when(), value_of)
    }

    pub(crate) fn holds(
        &self,
        conditions: &[Visibility],
        value_of: &impl Fn(&Knob) -> KnobValue,
    ) -> bool {
        property::holds(&self.knobs, conditions, value_of)
    }
}

/// Куда эффект ставят.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// На клип, слой или дорожку.
    Clip,
    /// На склейку двух клипов: это переход. Он получает обе картинки и долю пройденного пути.
    Cut,
}

/// На что действует эффект: от этого зависит, какому клипу его можно назначить.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EffectTarget {
    Picture,
    Sound,
}
