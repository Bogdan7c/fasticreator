//! `physics.keep`: досчитывает физику монтажа, какой её увидит экспорт, и кладёт файлом рядом с проектом. `physics.kept`: что уже лежит.
//!
//! Новый расчёт ложится рядом с прежним: на прежний ещё ссылается записанный проект, другая ветка или прошлое, к которому можно вернуться. Лишнее убирает [`forget`](super::forget), и только после записи
//! проекта.
use super::{
    HAND, confirmed,
    known::Working,
    nothing_to_count,
    place::Hold,
    recorder::{Bodies, Montage},
};
use crate::{
    engine::solids::{KeptShelf, MontagePhysics, NotRemoved},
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
use std::path::{Path, PathBuf};

pub const KEEP: &str = "physics.keep";
pub const KEPT: &str = "physics.kept";

/// Сколько убрали недописанного, которое бросили прежние версии программы.
pub(super) const REMOVED_ABANDONED: &str = "removed_abandoned";

/// Чего стоит файл человека: его пишут рядом с проектом, а стирают насовсем.
pub(super) const RIGHTS: &[Right] = &[Right::SaveProject, Right::WriteFiles];

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct KeepInput {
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

pub struct KeepErrand {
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
            summary: "Считает всю физику монтажа в качестве экспорта и кладёт её файлом рядом с проектом. Дальше показ и экспорт берут её готовой, а на другом компьютере всё падает точно так же. Лежит там \
                      такой же целый файл — сразу кончает. Прежние расчёты остаются: лишние уходят, когда проект записан и ни одной его ветке, ни отмене они не нужны.",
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
                reasons::FILE_OPEN_ELSEWHERE,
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
        let working = known.begins();
        let kept = keep(errand, underway, &working);
        drop(working);
        if !underway.should_stop() {
            let about = &underway.tools().ahead.known;
            about.hears_of(underway.project(), |known| known.physics.ended(&kept));
        }
        kept.map(|kept| Made::told(kept.told()))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![Telling {
            id: KEPT,
            summary: "Физика монтажа, который показывает окно: лежит ли она файлом рядом с проектом, цела ли и нет ли рядом расчёта от другого вида тех же предметов. Пусто — в нём никто не падает или окна \
                      нет: тогда о готовом скажет сама physics.keep.",
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            output: json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "is_checked": {
                            "type": "boolean",
                            "description": "Нет — файлы ещё проверяют, и остальному верить рано."
                        },
                        "beside_project_bytes": { "type": ["integer", "null"] },
                        "is_outdated": {
                            "type": "boolean",
                            "description": "Рядом с проектом лежит физика другого вида этого монтажа. Её не показывают."
                        },
                        "is_left_behind": {
                            "type": "boolean",
                            "description": "Она осталась рядом с прежним файлом проекта. Привезёт её physics.move."
                        },
                        "writing": {
                            "type": ["number", "null"],
                            "description": "Какая доля файла готова. Пусто — не пишут."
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
        let standing = known.kept.standing();
        let shown = known.kept.is_asked().then(|| {
            let standing = standing.as_deref();
            json!({
                "is_checked": standing.is_some(),
                "beside_project_bytes": standing.and_then(|own| own.kept),
                "is_outdated": standing.is_some_and(|own| !own.outdated.is_empty()),
                "is_left_behind": standing.is_some_and(|own| own.left_at.is_some()),
                "writing": known.working(),
            })
        });
        Ok(Reading {
            items: Value::Array(shown.into_iter().collect()),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::recorder::fake::trial(json!({}))
    }
}

/// Чем кончилось.
struct Kept {
    /// Отпечаток падения: у одинаковых одинаковое всё.
    print: String,
    bytes: u64,
    was_ready: bool,
}

impl Kept {
    fn at(path: &Path, was_ready: bool) -> Self {
        let name = path.file_stem().unwrap_or_default();
        Self {
            print: name.to_string_lossy().into_owned(),
            bytes: KeptShelf::size_of(path),
            was_ready,
        }
    }

    fn told(&self) -> Map<String, Value> {
        Map::from_iter([
            ("physics".to_owned(), json!(self.print)),
            ("bytes".to_owned(), json!(self.bytes)),
            ("was_ready".to_owned(), json!(self.was_ready)),
        ])
    }
}

/// Полка рядом с проектом и право на неё. Право отпускают, пока считают и пишут: за это время проект вправе переехать.
pub(super) fn beside(underway: &Underway<'_>) -> Result<(KeptShelf, Hold), Refusal> {
    let tools = underway.tools();
    let held = tools.ahead.place.hold()?;
    let shelf = tools.workshop.for_file()?.shelves.physics;
    Ok((shelf.moved_to(held.folder.clone()), held))
}

fn keep(
    errand: &KeepErrand,
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<Kept, Refusal> {
    // Раньше видеокарты: падать некому и с ней.
    MontagePhysics::of(&errand.document, &errand.knowledge).ok_or_else(nothing_to_count)?;
    drop(beside(underway)?);
    let montage = Montage {
        document: &errand.document,
        knowledge: &errand.knowledge,
    };
    let bodies = (underway.tools().ahead.recorder)(montage, underway)?;
    loop {
        let (shelf, _) = beside(underway)?;
        if let Some(path) = whole_on(&*bodies, &shelf, underway)? {
            return Ok(Kept::at(&path, true));
        }
        if let Some(path) = write(&*bodies, &shelf, underway, working)? {
            // Прежние расчёты остаются лежать: на них ещё ссылается записанный проект. Лишнее уберут после его записи.
            underway.tools().ahead.known.physics.kept.look_at_disk();
            return Ok(Kept::at(&path, false));
        }
    }
}

/// Лежащий рядом файл с этим падением, если он цел: читают его до конца. Испорченному больше не верят, и физику считают заново.
fn whole_on(
    bodies: &dyn Bodies,
    shelf: &KeptShelf,
    underway: &Underway<'_>,
) -> Result<Option<PathBuf>, Refusal> {
    let Some(kept) = bodies.kept_on(shelf) else {
        return Ok(None);
    };
    match kept.is_whole(&|| underway.should_stop()) {
        Ok(true) => Ok(Some(kept.path().to_owned())),
        Ok(false) => Err(left()),
        Err(error) => {
            eprintln!("{} испорчен: {error}", kept.path().display());
            Ok(None)
        }
    }
}

/// Пишет файл и ставит его на место. `None` — пока писали, проект сохранили в другом месте: начинают там, а посчитанное ещё в видеопамяти.
fn write(
    bodies: &dyn Bodies,
    shelf: &KeptShelf,
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<Option<PathBuf>, Refusal> {
    let path = bodies.place_on(shelf);
    let path = path
        .ok_or_else(|| Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE))?;
    let made_room = shelf.make_room();
    made_room.map_err(|error| not_written(&path, &error))?;
    let written = attempt(bodies, (shelf, &path), underway, working);
    if !matches!(written, Ok(true)) {
        // Папка рядом с проектом появляется вместе с файлом, а не раньше.
        KeptShelf::forget_folder_of(&path);
    }
    Ok(written?.then_some(path))
}

fn attempt(
    bodies: &dyn Bodies,
    (shelf, path): (&KeptShelf, &Path),
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<bool, Refusal> {
    let draft = underway.draft(Spot::Exactly(path.to_owned()))?;
    bodies.record(draft.path(), underway, &mut |share| {
        working.did(share);
        underway.report_in_loop(share);
    })?;
    let ready = draft.seal()?;
    let (now, _held) = beside(underway)?;
    if now != *shelf {
        return Ok(false);
    }
    // Целый файл не трогают никогда: под одним именем падение одно.
    if shelf.is_taken_by_spoiled(path) {
        confirmed(underway)?;
        let removed = KeptShelf::remove(&[path.to_owned()]);
        removed.map_err(|lost| not_written(path, &lost.why))?;
    }
    underway.publish(vec![ready])?;
    bodies.stands_at(path, shelf)?;
    Ok(true)
}

/// Имя файла остаётся хозяину.
pub(super) fn not_removed(lost: &NotRemoved) -> Refusal {
    eprintln!("{} не удалён: {}", lost.file.display(), lost.why);
    Refusal::new(RefusalCode::Failed)
        .because(reasons::PHYSICS_NOT_REMOVED)
        .with("why", lost.why.kind().to_string())
}
