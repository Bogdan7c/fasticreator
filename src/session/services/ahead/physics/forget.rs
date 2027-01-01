//! `physics.forget`: убирает физику, сохранённую рядом с проектом. Дальше её снова считает этот компьютер.
//!
//! Просит об этом человек — или прибираются сами, после удачной записи проекта: тогда уходит только то, на что не ссылается ни одна ветка записанного файла, ни нынешняя работа, ни отмена.
use super::{
    HAND, confirmed,
    keep::{REMOVED_ABANDONED, RIGHTS, beside, not_removed},
};
use crate::{
    engine::solids::{KeptShelf, MontagePhysics, Sorted},
    model::{knowledge::Knowledge, project::Project},
    session::{
        services::ahead::{measure::beside_projects, seen_from},
        works::{
            craft::{About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Wanted},
            standing::Situation,
            underway::{Underway, left},
        },
    },
};
use kernel::reasons;
use protocol::{
    ActsOn, FormatId, HistoryEffect, LookId, Place, Priority, Refusal, RefusalCode, Sequence,
    VariantId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{io, path::PathBuf};

pub const FORGET: &str = "physics.forget";

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForgetInput {
    /// Что убрать.
    #[serde(default)]
    pub what: ForgetWhat,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ForgetWhat {
    /// Физику названного монтажа: и верную, и устаревшую. Нужна она и другой ветке, формату или виду — отказ.
    #[default]
    Montage,
    /// То же, даже если она нужна ещё кому-то: у них она посчитается заново.
    MontageAnyway,
    /// Всё, на что больше не ссылается ни записанный проект, ни нынешняя работа, ни отмена. Так прибираются и сами после каждой записи проекта.
    Unneeded,
}

/// Монтаж, физику которого попросили убрать.
pub struct Named {
    /// Проект, в котором он лежит.
    document: Project,
    /// Он сам, каким его видно из названного места.
    seen: Project,
    knowledge: Knowledge,
    variant: VariantId,
    even_if_shared: bool,
}

pub enum ForgetErrand {
    Montage(Box<Named>),
    /// Проект записали в который-то раз, и рядом с ним могло остаться лишнее. `None` — об этом попросили.
    Unneeded(Option<u64>),
}

pub(super) struct Forget;

impl Craft for Forget {
    type Input = ForgetInput;
    type Errand = ForgetErrand;

    fn described(&self) -> Described {
        Described {
            id: FORGET,
            summary: "Удаляет с диска физику, сохранённую рядом с проектом: названного монтажа или всю лишнюю. Недописанное, брошенное прежними версиями, убирает тоже, а чужого в той папке не трогает.",
            doing: "Removing the kept physics",
            occupation: HAND,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: RIGHTS,
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::PROJECT_NOT_NAMED,
                reasons::FILE_OPEN_ELSEWHERE,
                reasons::PHYSICS_NEEDED_ELSEWHERE,
                reasons::PHYSICS_NOT_REMOVED,
            ],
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
        let errand = match input.what {
            ForgetWhat::Unneeded => ForgetErrand::Unneeded(None),
            what @ (ForgetWhat::Montage | ForgetWhat::MontageAnyway) => {
                ForgetErrand::Montage(Box::new(Named {
                    seen: seen_from(&frozen.document, &frozen.knowledge, &from)?,
                    document: frozen.document.clone(),
                    knowledge: frozen.knowledge.clone(),
                    variant: frozen.variant,
                    even_if_shared: what == ForgetWhat::MontageAnyway,
                }))
            }
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Проект только что записали: лишнее видно именно теперь.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, ForgetErrand>> {
        let saved = now.memory.ahead.physics.untidied();
        let wanted = saved.map(|saved| {
            Wanted::new(format!("saved-{saved}"), move || {
                beside_projects(ForgetErrand::Unneeded(Some(saved)), Priority::Background)
            })
        });
        wanted.into_iter().collect()
    }

    fn inputs(&self, _: &ForgetErrand, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none(
            "чьи файлы убрать, решают по монтажу, каким он был в миг просьбы: правка об этом не просила",
        )
    }

    fn make(&self, errand: &ForgetErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let known = &underway.tools().ahead.known.physics;
        let removed = match errand {
            ForgetErrand::Montage(named) => {
                let removed = forget(named, underway);
                known.ended(&removed);
                removed
            }
            ForgetErrand::Unneeded(saved) => {
                let removed = tidy(underway);
                if let Some(saved) = saved {
                    known.is_tidied(*saved);
                }
                removed
            }
        };
        // Не убрался один — о тех, что убрались, тоже надо знать. А после записи проекта убирать обычно нечего, и показ зря не тревожат.
        let is_quiet = matches!(errand, ForgetErrand::Unneeded(_));
        if !is_quiet || !matches!(removed, Ok(Removed { files: 0, .. })) {
            known.kept.look_at_disk();
        }
        let removed = removed?;
        let told = [
            ("removed".to_owned(), json!(removed.files)),
            (REMOVED_ABANDONED.to_owned(), json!(removed.abandoned)),
        ];
        Ok(Made::told(Map::from_iter(told)))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::recorder::fake::trial(json!({}))
    }
}

#[derive(Default)]
struct Removed {
    files: usize,
    /// Сколько недописанных файлов, брошенных прежними версиями.
    abandoned: usize,
}

fn not_read(error: &io::Error) -> Refusal {
    eprintln!("Папка рядом с проектом не прочиталась: {error}");
    let refusal = Refusal::new(RefusalCode::Failed).because(reasons::PHYSICS_NOT_REMOVED);
    refusal.with("why", error.kind().to_string())
}

/// Убирает физику названного монтажа.
fn forget(named: &Named, underway: &Underway<'_>) -> Result<Removed, Refusal> {
    let Named {
        document,
        seen,
        knowledge,
        variant,
        even_if_shared,
    } = named;
    let (shelf, _held) = beside(underway)?;
    let documents = underway.tools().ahead.place.documents().ok_or_else(left)?;
    // У своей ветки спрашивают о нынешнем виде: об этом и просили. А у остальных важно и то, что лежит в файле.
    let others = documents.variants.iter();
    let others: Vec<_> = others.filter(|(own, _)| own != variant).collect();
    let sorted = MontagePhysics::of_document(seen).map_or_else(
        || Ok(Sorted::default()),
        |montage| shelf.sorted_for((&montage, document), others.iter().map(|(_, own)| own)),
    );
    let Sorted { mut free, shared } = sorted.map_err(|error| not_read(&error))?;
    if !*even_if_shared && !shared.is_empty() {
        let mut variants: Vec<VariantId> = shared
            .iter()
            .filter_map(|(_, whose)| Some(others.get((*whose)?)?.0))
            .collect();
        variants.dedup();
        return Err(Refusal::new(RefusalCode::Conflict)
            .because(reasons::PHYSICS_NEEDED_ELSEWHERE)
            .with("variants", json!(variants)));
    }
    free.extend(shared.into_iter().map(|(path, _)| path));
    if let Some(montage) = MontagePhysics::of(seen, knowledge) {
        free.extend(shelf.spoiled_for(&montage));
    }
    let removed = remove(&free, &shelf, underway);
    // Своего могло и не быть, а папка от прошлого осталась.
    shelf.forget_empty_place();
    removed
}

/// Прибирает рядом с проектом: уходит то, на что больше никто не ссылается.
fn tidy(underway: &Underway<'_>) -> Result<Removed, Refusal> {
    let (shelf, held) = beside(underway)?;
    // Второе окно здесь ничем не удержать, и что нужно ему, не узнать.
    if !held.is_exclusive {
        return Ok(Removed::default());
    }
    let documents = underway.tools().ahead.place.documents().ok_or_else(left)?;
    if documents.project != held.project {
        return Ok(Removed::default());
    }
    let unneeded = shelf.unneeded(documents.all(), &|| underway.should_stop());
    let unneeded = unneeded.map_err(|error| not_read(&error))?;
    remove(&unneeded.ok_or_else(left)?, &shelf, underway)
}

/// Удаляет по одному, и перед каждым спрашивает ядро: вернуть удалённое нечем.
fn remove(
    files: &[PathBuf],
    shelf: &KeptShelf,
    underway: &Underway<'_>,
) -> Result<Removed, Refusal> {
    let mut removed = Removed::default();
    for file in files {
        confirmed(underway)?;
        let own = KeptShelf::remove(std::slice::from_ref(file));
        removed.files += own.map_err(|lost| not_removed(&lost))?;
    }
    confirmed(underway)?;
    removed.abandoned = shelf.sweep();
    Ok(removed)
}
