//! `physics.keep`: досчитывает физику монтажа, какой её увидит экспорт, и кладёт файлом: в кеш этого компьютера или рядом с проектом. `physics.kept`: что уже лежит.
use super::{
    HAND,
    known::Working,
    not_named, nothing_to_count,
    recorder::{Bodies, Montage},
};
use crate::{
    engine::{
        cache_kind::CacheKind,
        solids::{KeepPlace, KeptShelf, MontagePhysics, NotRemoved},
    },
    model::{knowledge::Knowledge, project::Project},
    session::{
        services::ahead::seen_from,
        works::{
            craft::{About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Telling},
            drafts::{Place as Spot, not_written},
            tools::Memory,
            underway::{Underway, left},
        },
    },
};
use kernel::{Reading, ReadingAsked, reasons};
use protocol::{
    ActsOn, FormatId, HistoryEffect, LookId, Place, Refusal, RefusalCode, Right, Sequence, Value,
    VariantId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::path::Path;

pub const KEEP: &str = "physics.keep";
pub const KEPT: &str = "physics.kept";

/// Сколько убрали недописанного, которое бросили прежние версии программы.
pub(super) const REMOVED_ABANDONED: &str = "removed_abandoned";

/// Чего стоит файл человека: его пишут рядом с проектом, а стирают насовсем.
pub(super) const RIGHTS: &[Right] = &[Right::SaveProject, Right::WriteFiles];

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepInput {
    pub place: KeptIn,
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

/// Куда положить посчитанное.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum KeptIn {
    /// В кеш этого компьютера: показ и экспорт возьмут готовое.
    Cache,
    /// Рядом с файлом проекта: на другом компьютере всё упадёт точно так же.
    Project,
}

impl From<KeptIn> for KeepPlace {
    fn from(place: KeptIn) -> Self {
        match place {
            KeptIn::Cache => Self::Cache,
            KeptIn::Project => Self::Project,
        }
    }
}

pub struct KeepErrand {
    place: KeptIn,
    /// Откуда смотрят на монтаж.
    from: Place,
    /// Он сам, каким его оттуда видно.
    document: Project,
    knowledge: Knowledge,
}

pub(super) struct Keep;

impl Craft for Keep {
    type Input = KeepInput;
    type Errand = KeepErrand;

    fn described(&self) -> Described {
        Described {
            id: KEEP,
            summary: "Считает всю физику монтажа в качестве экспорта и кладёт её файлом: в кеш или рядом с проектом. Дальше показ и экспорт берут её готовой, а на другом компьютере \
                      всё падает точно так же. Устаревшие файлы рядом с проектом убирает, когда новый уже на месте, а заодно и недописанное, брошенное прежними версиями. Лежит там такой же — сразу кончает.",
            doing: "Keeping the physics",
            occupation: HAND,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: RIGHTS,
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                reasons::PHYSICS_NOTHING,
                reasons::PROJECT_NOT_NAMED,
                reasons::ENGINE_FAILED,
                reasons::RESULT_NOT_STORED,
                reasons::CARD_NOT_OPENED,
            ],
        }
    }

    fn variant_of(&self, input: &KeepInput) -> Option<VariantId> {
        input.variant
    }

    fn order(&self, input: KeepInput, asking: &Asking<'_>) -> Result<Ordered<KeepErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let from = Place {
            variant: frozen.variant,
            sequence: input.sequence,
            look: input.look,
            format: input.format,
        };
        let errand = KeepErrand {
            place: input.place,
            document: seen_from(&frozen.document, &frozen.knowledge, &from)?,
            knowledge: frozen.knowledge.clone(),
            from,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Вход — отпечаток самого падения. Правят то, что в нём не участвует, — запись идёт дальше.
    fn inputs(&self, errand: &KeepErrand, document: &Project, knowledge: &Knowledge) -> Inputs {
        let seen = seen_from(document, knowledge, &errand.from).ok();
        let physics = seen.and_then(|seen| {
            let physics = MontagePhysics::of(&seen, knowledge)?;
            Some((physics, seen))
        });
        let print = physics.as_ref().map_or(0, |(physics, _)| physics.print());
        let inputs = Inputs::of([("physics".to_owned(), print)]);
        let files = physics.iter();
        inputs.with_files(files.flat_map(|(physics, seen)| physics.sources(seen)))
    }

    fn make(&self, errand: &KeepErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let known = &underway.tools().ahead.known.physics;
        let working = known.begins(errand.place.into());
        let kept = keep(errand, underway, &working);
        drop(working);
        if !underway.should_stop() {
            let about = &underway.tools().ahead.known;
            about.hears_of(underway.project(), |known| known.physics.ended(&kept));
        }
        kept.map(|kept| Made::told(kept.told(errand.place)))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![Telling {
            id: KEPT,
            summary: "Физика монтажа, который показывает окно: лежит ли она файлом в кеше и рядом с проектом, и нет ли рядом устаревшей. Пусто — в нём никто не падает или окна \
                      нет: тогда о готовом скажет сама physics.keep.",
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            output: json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "in_cache": { "type": "boolean" },
                        "beside_project_bytes": { "type": ["integer", "null"] },
                        "is_outdated": {
                            "type": "boolean",
                            "description": "Рядом с проектом лежит физика прежнего вида монтажа. Её не показывают."
                        },
                        "writing": {
                            "type": ["object", "null"],
                            "properties": {
                                "place": { "enum": ["cache", "project"] },
                                "share": { "type": "number" }
                            }
                        }
                    }
                }
            }),
            rights: &[Right::ReadProject],
            acts_on: ActsOn::Whole,
            refusals: &[],
        }]
    }

    fn read(&self, _: &ReadingAsked<'_>, memory: &Memory) -> Result<Reading, Refusal> {
        let known = &memory.ahead.physics;
        let writing = known.working().map(|(place, share)| {
            let place = match place {
                KeepPlace::Cache => KeptIn::Cache,
                KeepPlace::Project => KeptIn::Project,
            };
            json!({ "place": place, "share": share })
        });
        let shown = known.kept.shown().map(|standing| {
            json!({
                "in_cache": standing.is_prepared,
                "beside_project_bytes": standing.kept,
                "is_outdated": !standing.outdated.is_empty(),
                "writing": writing,
            })
        });
        Ok(Reading {
            items: Value::Array(shown.into_iter().collect()),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::recorder::fake::trial(json!({ "place": "cache" }))
    }
}

/// Чем кончилось.
struct Kept {
    /// Отпечаток падения: у одинаковых одинаковое всё.
    print: String,
    bytes: u64,
    was_ready: bool,
    /// Сколько устаревших файлов убрали.
    removed: usize,
    /// И сколько недописанных, брошенных прежними версиями.
    swept: usize,
}

impl Kept {
    fn told(&self, place: KeptIn) -> Map<String, Value> {
        Map::from_iter([
            ("place".to_owned(), json!(place)),
            ("physics".to_owned(), json!(self.print)),
            ("bytes".to_owned(), json!(self.bytes)),
            ("was_ready".to_owned(), json!(self.was_ready)),
            ("removed_outdated".to_owned(), json!(self.removed)),
            (REMOVED_ABANDONED.to_owned(), json!(self.swept)),
        ])
    }
}

fn keep(
    errand: &KeepErrand,
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<Kept, Refusal> {
    // Раньше видеокарты: падать некому и с ней.
    MontagePhysics::of(&errand.document, &errand.knowledge).ok_or_else(nothing_to_count)?;
    let tools = underway.tools();
    let shelf = tools.workshop.for_file()?.shelves.physics;
    if errand.place == KeptIn::Project && shelf.beside_project.is_none() {
        return Err(not_named());
    }
    let montage = Montage {
        document: &errand.document,
        knowledge: &errand.knowledge,
    };
    let bodies = (tools.ahead.recorder)(montage, underway)?;
    let own_place = bodies.place_on(&shelf, errand.place.into());
    let path = own_place
        .ok_or_else(|| Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE))?;
    let was_ready = bodies.is_ready_at(&path);
    if !was_ready {
        let written = write(&*bodies, (&shelf, errand.place, &path), underway, working);
        if written.is_err() && errand.place == KeptIn::Project {
            // Папка рядом с проектом появляется вместе с файлом, а не раньше.
            KeptShelf::forget_folder_of(&path);
        }
        written?;
    }
    let swept = shelf.sweep(errand.place.into());
    // Прежние убирают, только когда новый уже на месте.
    let outdated = match errand.place {
        KeptIn::Cache => Vec::new(),
        KeptIn::Project => bodies.standing(&shelf).outdated,
    };
    let removed = KeptShelf::remove(&outdated);
    tools.ahead.known.physics.kept.look_at_disk();
    let bytes = KeptShelf::size_of(&path);
    let name = path.file_stem().unwrap_or_default();
    Ok(Kept {
        print: name.to_string_lossy().into_owned(),
        bytes,
        was_ready,
        removed: removed.map_err(|lost| not_removed(&lost))?,
        swept,
    })
}

/// Пишет файл и ставит его на место. Кеш могли очистить посреди дела: тогда начинают сначала, и посчитанное ещё в видеопамяти.
fn write(
    bodies: &dyn Bodies,
    (shelf, place, path): (&KeptShelf, KeptIn, &Path),
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<(), Refusal> {
    let gates = &underway.tools().ahead.gates;
    let kind = CacheKind::Physics;
    loop {
        let era = gates.era(kind);
        let was_cleared = || place == KeptIn::Cache && gates.era(kind) != era;
        match attempt(bodies, (shelf, place, path), underway, working) {
            Err(_) if was_cleared() && !underway.should_stop() => {}
            outcome => return outcome,
        }
    }
}

fn attempt(
    bodies: &dyn Bodies,
    (shelf, place, path): (&KeptShelf, KeptIn, &Path),
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<(), Refusal> {
    let made_room = shelf.make_room(place.into());
    made_room.map_err(|error| not_written(path, &error))?;
    let draft = underway.draft(Spot::Exactly(path.to_owned()))?;
    bodies.record(draft.path(), underway, &mut |share| {
        working.did(share);
        underway.report_in_loop(share);
    })?;
    let ready = draft.seal()?;
    // С этого мига и пока о файле не расскажут, полку не чистят: «готово» о стёртом никому не нужно.
    let _writing = match place {
        KeptIn::Project => None,
        KeptIn::Cache => {
            let gates = &underway.tools().ahead.gates;
            let writing = gates.write(CacheKind::Physics, &|| underway.should_stop());
            Some(writing.ok_or_else(left)?)
        }
    };
    forget_spoiled(bodies, path)?;
    underway.publish(vec![ready])?;
    bodies.stands_at(path)
}

/// Под этим именем лежит испорченный файл. Имя обещает это самое падение, так что нужен он не был никому, а новому мешает.
fn forget_spoiled(bodies: &dyn Bodies, path: &Path) -> Result<(), Refusal> {
    if bodies.is_ready_at(path) {
        return Ok(());
    }
    let removed = KeptShelf::remove(&[path.to_owned()]);
    removed.map_or_else(|lost| Err(not_written(path, &lost.why)), |_| Ok(()))
}

/// Имя файла остаётся хозяину.
pub(super) fn not_removed(lost: &NotRemoved) -> Refusal {
    eprintln!("{} не удалён: {}", lost.file.display(), lost.why);
    Refusal::new(RefusalCode::Failed)
        .because(reasons::PHYSICS_NOT_REMOVED)
        .with("why", lost.why.kind().to_string())
}
