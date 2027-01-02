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
    waiting::{self, Whole, Whose},
};
use crate::{
    engine::solids::{
        Aside, CountedOn, DocumentPrint, KeptFile, KeptShelf, KeptTrouble, MontagePhysics,
        NotRemoved, TRIES, is_replaced, is_spoiling,
    },
    model::{knowledge::Knowledge, project::Project},
    session::{
        services::ahead::seen_from,
        works::{
            craft::{About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Telling},
            drafts::{Place as Spot, Ready, not_written},
            tools::Memory,
            underway::{Underway, left},
        },
    },
};
use kernel::{Reading, ReadingAsked, reasons};
use operations::wire::ids::Numbered as _;
use protocol::{
    ActsOn, FormatId, HistoryEffect, LookId, Place, Refusal, RefusalCode, Right, Sequence, Value,
    VariantId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const KEEP: &str = "physics.keep";
pub const KEPT: &str = "physics.kept";

/// Сколько убрали недописанного, которое бросили прежние версии программы.
pub(super) const REMOVED_ABANDONED: &str = "removed_abandoned";

/// Что не так с файлом, где лежит это самое падение.
const TROUBLE: &str = "trouble";

const fn trouble_name(trouble: KeptTrouble) -> &'static str {
    match trouble {
        KeptTrouble::Damaged(CountedOn::ThisComputer) => "damaged",
        KeptTrouble::Damaged(CountedOn::AnotherComputer) => "damaged_from_elsewhere",
        KeptTrouble::Unreadable => "unreadable",
        KeptTrouble::FolderUnreadable => "folder_unreadable",
    }
}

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
    /// По какой правке какой ветки: по ней узнают, разобрали ли службы этот самый монтаж.
    whose: Whose,
    /// Отпечаток этого же падения по одному документу, без звука и прочих ответов служб: по нему потом решают, нужен ли файл проекту. `None` — без них никто не падает.
    print: Option<DocumentPrint>,
}

pub(super) struct Keep;

impl Craft for Keep {
    type Input = KeepInput;
    type Errand = KeepErrand;

    fn described(&self) -> Described {
        Described {
            id: KEEP,
            summary: "Считает всю физику монтажа в качестве экспорта и кладёт её файлом рядом с проектом. Дальше показ и экспорт берут её готовой, а на другом компьютере всё падает точно так же. Лежит там \
                      такой же целый файл — сразу кончает. Предметы, о которые стукаются, ещё вырезают или убирают тряску у их ролика — сперва дожидается: чего именно, говорит waits_for в \
                      physics.kept. Прежние расчёты остаются: лишние уходят, когда проект записан и ни одной его ветке, ни отмене они не нужны.",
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
                reasons::PHYSICS_NOT_WHOLE,
                reasons::MASKS_MODEL_ABSENT,
                reasons::PROJECT_NOT_NAMED,
                reasons::PHYSICS_FOLDER_BUSY,
                reasons::FILE_OPEN_ELSEWHERE,
                reasons::FILE_NOT_READ,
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
        let plain = seen_from(&frozen.document, &Knowledge::default(), &from)?;
        let errand = KeepErrand {
            print: MontagePhysics::of_document(&plain).map(|own| own.document_print()),
            document: seen_from(&frozen.document, &frozen.knowledge, &from)?,
            knowledge: frozen.knowledge.clone(),
            whose: Whose {
                project: frozen.project,
                variant: frozen.variant,
                revision: frozen.revision,
            },
            from,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Вход — отпечаток самого падения. Правят то, что в нём не участвует, — запись идёт дальше. Пути камеры, которых не было в миг просьбы, работа ждёт сама, и их приход её не роняет.
    fn inputs(&self, errand: &KeepErrand, document: &Project, knowledge: &Knowledge) -> Inputs {
        let knowledge = &known_since(&errand.knowledge, document, knowledge);
        let seen = seen_from(document, knowledge, &errand.from).ok();
        let physics = seen.and_then(|seen| {
            let physics = MontagePhysics::of(&seen, knowledge)?;
            Some((physics, seen))
        });
        let print = physics.as_ref().map_or(0, |(physics, _)| physics.print());
        let inputs = Inputs::of([("physics".to_owned(), print)]);
        let files = physics.iter();
        let inputs = inputs.with_files(files.flat_map(|(physics, seen)| physics.sources(seen)));
        // И файлы, по которым эти пути считают.
        let orders = document.steady_orders().into_iter();
        inputs.with_files(orders.filter_map(|order| document.media_source(order.source)))
    }

    fn make(&self, errand: &KeepErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let known = &underway.tools().ahead.known.physics;
        let working = known.begins();
        let kept = keep(errand, underway, &working);
        drop(working);
        if !underway.should_stop() {
            let about = &underway.tools().ahead.known;
            about.hears_of(underway.project(), |known| {
                known.physics.ended(Some(&errand.from), &kept);
            });
        }
        kept.map(|kept| Made::told(kept.told()))
    }

    fn readings(&self) -> Vec<Telling> {
        vec![Telling {
            id: KEPT,
            summary: "Физика монтажа, который показывает окно: лежит ли она файлом рядом с проектом, цела ли и нет ли рядом расчёта от другого вида тех же предметов. Пусто — в нём никто не падает или окна \
                      нет: тогда о готовом скажет сама physics.keep, а пока она идёт, здесь видно её ход.",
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
                        "is_for_former_look": {
                            "type": "boolean",
                            "description": "Падение в файле то самое, но записали его, когда предметы выглядели или назывались иначе. Здесь он играет, а на другом компьютере физику посчитали бы заново. physics.keep \
                                            перепишет его, ничего не считая."
                        },
                        "trouble": {
                            "enum": [null, "damaged", "damaged_from_elsewhere", "unreadable", "folder_unreadable"],
                            "description": "Почему файла с этим падением всё равно что нет. damaged — он испорчен; damaged_from_elsewhere — испорчен, а считали его на другом компьютере, и новый расчёт \
                                            выйдет немного иначе; unreadable — диск его сейчас не отдаёт; folder_unreadable — не прочиталась сама папка рядом с проектом, и есть ли в \
                                            ней что-нибудь, неизвестно."
                        },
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
                        },
                        "waits_for": {
                            "type": ["object", "null"],
                            "description": "Чего ждёт запись: без этого падение вышло бы другим. what — силуэта (object_mask), накидки (cover) или пути камеры (steady_path), clip — на каком клипе, share — \
                                            какая доля готова.",
                            "properties": {
                                "what": { "enum": ["object_mask", "cover", "steady_path"] },
                                "clip": { "type": "string" },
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
        let standing = known.kept.standing();
        let awaited = known.awaited();
        let is_writing = known.working().is_some();
        let shown = (known.kept.is_asked() || is_writing).then(|| {
            let standing = standing.as_deref();
            json!({
                "is_checked": standing.is_some(),
                "beside_project_bytes": standing.and_then(|own| own.kept),
                "is_for_former_look": standing.is_some_and(|own| own.is_for_former_look),
                TROUBLE: standing.and_then(|own| own.trouble).map(trouble_name),
                "is_outdated": standing.is_some_and(|own| !own.outdated.is_empty()),
                "is_left_behind": standing.is_some_and(|own| own.left_at.is_some()),
                // Пока ждут, не пишут ещё ничего.
                "writing": known.working().filter(|_| awaited.is_none()),
                "waits_for": awaited.map(|own| json!({
                    "what": own.what.name(),
                    "clip": own.clip.name(),
                    "share": own.share,
                })),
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

/// Когда физику посчитали.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Counting {
    /// Раньше: она уже лежала рядом.
    WasDone,
    DoneNow,
}

/// Чем кончилось.
struct Kept {
    /// Отпечаток падения: у одинаковых одинаковое всё.
    print: String,
    bytes: u64,
    counting: Counting,
    /// Рядом лежал испорченный файл с этим же падением.
    damaged: Option<CountedOn>,
}

impl Kept {
    fn at(path: &Path, counting: Counting, damaged: Option<CountedOn>) -> Self {
        let name = path.file_stem().unwrap_or_default();
        Self {
            print: name.to_string_lossy().into_owned(),
            bytes: KeptShelf::size_of(path),
            counting,
            damaged,
        }
    }

    fn told(&self) -> Map<String, Value> {
        Map::from_iter([
            ("physics".to_owned(), json!(self.print)),
            ("bytes".to_owned(), json!(self.bytes)),
            (
                "was_ready".to_owned(),
                json!(self.counting == Counting::WasDone),
            ),
            (
                TROUBLE.to_owned(),
                json!(
                    self.damaged
                        .map(|on| trouble_name(KeptTrouble::Damaged(on)))
                ),
            ),
        ])
    }
}

/// Как часто снова спрашивать занятую папку. Не настройка: сколько её ждать, человек выбирает сам (`physics_folder_wait_seconds`), а чаще спрашивать незачем, реже — было бы заметно.
const ASKS_FOR_FOLDER_EVERY: Duration = Duration::from_millis(50);

/// Полка рядом с проектом и право на неё. Право отпускают, пока считают и пишут: за это время проект вправе переехать.
pub(super) fn beside(underway: &Underway<'_>) -> Result<(KeptShelf, Hold), Refusal> {
    let tools = underway.tools();
    // Раньше замка: и он заводит рядом с папкой файл, а кому туда нельзя, тот не заведёт и его.
    if let Some(folder) = tools.ahead.place.folder() {
        entered_folder(underway, &folder)?;
    }
    let started = Instant::now();
    let held = loop {
        match tools.ahead.place.hold() {
            Err(refusal) if is_folder_busy(&refusal) => {
                if underway.should_stop() {
                    return Err(left());
                }
                if started.elapsed() > underway.settings().physics_folder_wait {
                    return Err(refusal);
                }
                underway.step();
                underway.wait_for_news_within(ASKS_FOR_FOLDER_EVERY);
            }
            held => break held?,
        }
    };
    Ok((shelf_at(&held, underway)?, held))
}

/// Папку держит другое окно: оно ставит туда файл или прибирает.
pub(super) fn is_folder_busy(refusal: &Refusal) -> bool {
    refusal.reason.as_deref() == Some(reasons::PHYSICS_FOLDER_BUSY)
}

/// Полка на месте, право на которое уже взяли.
pub(super) fn shelf_at(held: &Hold, underway: &Underway<'_>) -> Result<KeptShelf, Refusal> {
    // Чтобы найти файлы и убрать лишние, видеокарта не нужна.
    let shelf = underway.tools().workshop.shelves()?.physics;
    Ok(shelf.moved_to(held.folder.clone()))
}

/// Где эта папка на самом деле и пускают ли туда заказчика. Спрашивают перед каждой записью и каждым удалением, и работа с этого мига держится на ответе: закроют папку — она кончится. Дальше
/// пользуются ответом, а не прежним путём: ссылку могли и перевести.
pub(super) fn entered_folder(underway: &Underway<'_>, folder: &Path) -> Result<PathBuf, Refusal> {
    let unreadable = || Refusal::new(RefusalCode::Forbidden).because(reasons::PATH_UNREADABLE);
    let named = folder.to_str().ok_or_else(unreadable)?;
    let real = underway.enter(Right::WriteFiles, named)?;
    Ok(real.as_path().to_owned())
}

/// То же о файле в папке. Ссылкой здесь бывает только папка: окажись ею сам файл, меняют и убирают её, а не то, на что она указывает.
pub(super) fn entered(underway: &Underway<'_>, file: &Path) -> Result<PathBuf, Refusal> {
    let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else {
        return Err(Refusal::new(RefusalCode::Forbidden).because(reasons::PATH_UNREADABLE));
    };
    Ok(entered_folder(underway, folder)?.join(name))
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
        print: errand.print.ok_or_else(nothing_to_count)?,
    };
    let mut damaged = None;
    let mut whole = waiting::whole(montage, errand.whose, underway, working)?;
    loop {
        let bodies = &*whole.bodies;
        let (shelf, _) = beside(underway)?;
        let kept = whole_on(bodies, &shelf, underway)?;
        damaged = damaged.or_else(|| bodies.damage_on(&shelf));
        let source = match &kept {
            Some(kept) if kept.is_named_right() => {
                let path = kept.path();
                stands(&shelf, (path, Counting::WasDone), underway);
                return Ok(Kept::at(path, Counting::WasDone, damaged));
            }
            // Падение то же, а предметы перекрасили или переименовали: считать нечего, но на другом компьютере такой файл не узнали бы.
            Some(kept) => Source::Former(kept),
            None => Source::Works,
        };
        let counting = match source {
            Source::Former(_) => Counting::WasDone,
            Source::Works => Counting::DoneNow,
        };
        let written = write(&whole, source, &shelf, underway, working);
        // Файл испортился уже после проверки. Больше ему не верят, и падение считают заново.
        let is_source_lost = kept.as_ref().is_some_and(KeptFile::is_rejected);
        if written.is_err() && is_source_lost && !underway.should_stop() {
            continue;
        }
        if let Some(path) = written? {
            // Прежние расчёты остаются лежать: на них ещё ссылается записанный проект. Лишнее уберут после его записи.
            stands(&shelf, (&path, Counting::DoneNow), underway);
            underway.tools().ahead.known.physics.kept.look_at_disk();
            return Ok(Kept::at(&path, counting, damaged));
        }
        // Путь камеры, которого дождались, успели уточнить: пришли края кадра. Тела стояли бы не там, где их показывают.
        if !whole.is_still_so(underway) {
            whole = waiting::whole(montage, errand.whose, underway, working)?;
        }
    }
}

/// Ответы, по которым узнают, то ли это ещё падение. Пути камеры, которых не было в миг просьбы (`then`), работа ждёт сама: для неё они не новость.
fn known_since(then: &Knowledge, document: &Project, now: &Knowledge) -> Knowledge {
    let orders = document.steady_orders().into_iter();
    let questions = orders.filter_map(|order| document.steady_question(order));
    let known = questions.filter(|own| then.steady_pictures().settled(own).is_some());
    let told = known.map(|own| {
        let told = now.steady_pictures().told(&own);
        (own, told)
    });
    now.with_steady_pictures(told.collect())
}

/// Рассказывает, что файл на месте и что рядом лежит от того же монтажа.
fn stands(shelf: &KeptShelf, (path, counting): (&Path, Counting), underway: &Underway<'_>) {
    let others = shelf.same_on_paper(path).unwrap_or_else(|error| {
        // Прежние останутся лежать: место они займут, а показу не помешают.
        eprintln!("Файлы рядом с проектом не прочитались: {error}");
        Vec::new()
    });
    let known = &underway.tools().ahead.known.physics;
    known.stands(path, counting, &others);
}

/// Откуда взять ленту для нового файла.
#[derive(Clone, Copy)]
enum Source<'a> {
    /// Посчитать.
    Works,
    /// Из файла с тем же падением, записанного для прежнего вида предметов.
    Former(&'a KeptFile),
}

/// Лежащий рядом файл с этим падением, если он цел: читают его до конца. Испорченному больше не верят, и физику считают заново.
fn whole_on(
    bodies: &dyn Bodies,
    shelf: &KeptShelf,
    underway: &Underway<'_>,
) -> Result<Option<KeptFile>, Refusal> {
    let unread = |error: &io::Error| {
        let folder = shelf.beside_project.as_deref().unwrap_or(Path::new(""));
        not_written(folder, error)
    };
    let mut replaced = 0;
    // Испорченный выбывает, и следом могут предложить другой.
    while let Some(kept) = bodies.kept_on(shelf).map_err(|error| unread(&error))? {
        match kept.is_whole(&|| underway.should_stop()) {
            Ok(true) => return Ok(Some(kept)),
            Ok(false) => return Err(left()),
            Err(error) if is_spoiling(&error) => {
                eprintln!("{} испорчен: {error}", kept.path().display());
            }
            // Пока читали, положили другой: он, возможно, и есть нужный.
            Err(error) if is_replaced(&error) && replaced + 1 < TRIES => replaced += 1,
            // Диск не отдал файла, а сам он, возможно, цел. Писать рядом такой же незачем: место под этим именем занято.
            Err(error) => return Err(not_written(kept.path(), &error)),
        }
    }
    Ok(None)
}

/// Пишет файл и ставит его на место. `None` — пока писали, проект сохранили в другом месте или уточнили путь камеры: начинают снова, а посчитанное ещё в видеопамяти.
fn write(
    whole: &Whole<'_>,
    source: Source<'_>,
    shelf: &KeptShelf,
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<Option<PathBuf>, Refusal> {
    let path = whole.bodies.place_on(shelf);
    let path = path
        .ok_or_else(|| Refusal::new(RefusalCode::Unavailable).because(reasons::ENGINE_NOT_HERE))?;
    let written = attempt(whole, source, (shelf, &path), underway, working);
    // Папка рядом с проектом появляется вместе с файлом, а не раньше. Занята она — другое окно как раз кладёт туда своё.
    if !matches!(written, Ok(true))
        && let Ok(_held) = underway.tools().ahead.place.hold()
    {
        KeptShelf::forget_folder_of(&path);
    }
    Ok(written?.then_some(path))
}

fn attempt(
    whole: &Whole<'_>,
    source: Source<'_>,
    (shelf, path): (&KeptShelf, &Path),
    underway: &Underway<'_>,
    working: &Working<'_>,
) -> Result<bool, Refusal> {
    let bodies = &*whole.bodies;
    let (place, draft) = {
        // Папку заводят и занимают черновиком под замком: сосед, уходя, пустую убирает.
        let (now, _held) = beside(underway)?;
        if now != *shelf {
            return Ok(false);
        }
        let place = entered(underway, path)?;
        let made_room = shelf.make_room();
        made_room.map_err(|error| not_written(path, &error))?;
        let draft = underway.draft(Spot::Exactly(place.clone()))?;
        (place, draft)
    };
    let mut did = |share| {
        working.did(share);
        underway.report_in_loop(share);
    };
    match source {
        Source::Works => bodies.record(draft.path(), underway, &mut did)?,
        Source::Former(kept) => bodies.rewrite(kept, draft.path(), underway, &mut did)?,
    }
    let ready = draft.seal()?;
    let (now, _held) = beside(underway)?;
    // Писали долго: и проект мог переехать, и ссылку могли перевести.
    if now != *shelf || entered(underway, path)? != place || !whole.is_still_so(underway) {
        return Ok(false);
    }
    put(ready, (shelf, path), &place, underway)?;
    bodies.stands_at(path, shelf)?;
    Ok(true)
}

/// Ставит готовый файл на место, пока папка за нами. Целый не трогают никогда: под одним именем падение одно. Испорченный уступает место, но не раньше, чем новому разрешили встать, а не встал
/// новый — прежний возвращается. `path` — под каким именем его знает полка, `place` — где это на самом деле: о порче помнят по имени.
pub(super) fn put(
    ready: Ready,
    (shelf, path): (&KeptShelf, &Path),
    place: &Path,
    underway: &Underway<'_>,
) -> Result<(), Refusal> {
    // Живёт до конца: что с прежним делать дальше, решает то, встал ли новый.
    let _former = if shelf.is_taken_by_spoiled(path) {
        confirmed(underway)?;
        Some(Aside::of(place).map_err(|error| not_written(place, &error))?)
    } else {
        None
    };
    underway.publish(vec![ready])?;
    Ok(())
}

/// Имя файла остаётся хозяину.
pub(super) fn not_removed(lost: &NotRemoved) -> Refusal {
    eprintln!("{} не удалён: {}", lost.file.display(), lost.why);
    Refusal::new(RefusalCode::Failed)
        .because(reasons::PHYSICS_NOT_REMOVED)
        .with("why", lost.why.kind().to_string())
}
