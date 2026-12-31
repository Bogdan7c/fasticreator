//! `physics.forget`: убирает физику, сохранённую рядом с проектом. Дальше её снова считает этот компьютер.
use super::{
    HAND,
    keep::{REMOVED_ABANDONED, RIGHTS, not_removed},
    not_named,
};
use crate::{
    engine::solids::{KeepPlace, KeptShelf, MontagePhysics},
    model::{knowledge::Knowledge, project::Project},
    session::{
        services::ahead::seen_from,
        works::{
            craft::{About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife},
            underway::Underway,
        },
    },
};
use kernel::reasons;
use protocol::{ActsOn, FormatId, HistoryEffect, LookId, Place, Refusal, Sequence, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};

pub const FORGET: &str = "physics.forget";

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForgetInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variant: Option<VariantId>,
    #[serde(default)]
    pub sequence: Sequence,
    /// Вид графики. Не назван — первый.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<LookId>,
    /// Формат кадра проекта. Не назван — основной.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatId>,
}

pub struct ForgetErrand {
    /// Монтаж, каким его видно из названного места.
    document: Project,
    knowledge: Knowledge,
}

pub(super) struct Forget;

impl Craft for Forget {
    type Input = ForgetInput;
    type Errand = ForgetErrand;

    fn described(&self) -> Described {
        Described {
            id: FORGET,
            summary: "Удаляет с диска физику этого монтажа, сохранённую рядом с проектом, и верную, и устаревшую. Недописанное, брошенное прежними версиями, убирает тоже, а чужого в той папке не трогает. В кеше готовое остаётся.",
            doing: "Removing the kept physics",
            occupation: HAND,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: RIGHTS,
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[reasons::PROJECT_NOT_NAMED, reasons::PHYSICS_NOT_REMOVED],
        }
    }

    fn variant_of(&self, input: &ForgetInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: ForgetInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<ForgetErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let from = Place {
            variant: frozen.variant,
            sequence: input.sequence,
            look: input.look,
            format: input.format,
        };
        let errand = ForgetErrand {
            document: seen_from(&frozen.document, &frozen.knowledge, &from)?,
            knowledge: frozen.knowledge.clone(),
        };
        Ok(Ordered::about(frozen, errand))
    }

    fn inputs(&self, _: &ForgetErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none(
            "чьи файлы убрать, решают по монтажу, каким он был в миг просьбы: правка об этом не просила",
        )
    }

    fn make(&self, errand: &ForgetErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let known = &tools.ahead.known.physics;
        let removed = tools.workshop.for_file().and_then(|kit| {
            let shelf = kit.shelves.physics;
            if shelf.beside_project.is_none() {
                return Err(not_named());
            }
            let swept = shelf.sweep(KeepPlace::Project);
            let physics = MontagePhysics::of(&errand.document, &errand.knowledge);
            let files = physics.map_or_else(Vec::new, |own| own.files_beside(&shelf));
            let removed = KeptShelf::remove(&files);
            // Своего могло и не быть, а папка от прошлого осталась.
            shelf.forget_empty_place();
            Ok((removed.map_err(|lost| not_removed(&lost))?, swept))
        });
        known.ended(&removed);
        // Не убрался один — о тех, что убрались, тоже надо знать.
        known.kept.look_at_disk();
        let (removed, swept) = removed?;
        let told = [
            ("removed".to_owned(), json!(removed)),
            (REMOVED_ABANDONED.to_owned(), json!(swept)),
        ];
        Ok(Made::told(Map::from_iter(told)))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::recorder::fake::trial(json!({}))
    }
}
