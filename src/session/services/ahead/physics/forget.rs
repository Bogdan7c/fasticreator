//! `physics.forget`: убирает физику, сохранённую рядом с проектом. Дальше её снова считает этот компьютер.
//!
//! Просит об этом человек — или прибираются сами, после удачной записи проекта: тогда уходит только то, на что не ссылается ни одна ветка записанного файла, ни нынешняя работа, ни отмена.
use super::{
    HAND, confirmed,
    keep::{
        REMOVED_ABANDONED, RIGHTS, beside, entered, entered_folder, is_folder_busy, not_removed,
        shelf_at,
    },
    place::{Documents, Evidence, Hold, NoDocuments},
};
use crate::{
    engine::solids::{KeptShelf, MontagePhysics, Sorted},
    model::{knowledge::Knowledge, project::Project},
    session::{
        services::ahead::{measure::beside_projects, seen_from},
        works::{
            craft::{About, Asking, Craft, Described, Inputs, Made, Ordered, SignsOfLife, Wanted},
            standing::Situation,
            tools::Memory,
            underway::{Underway, left},
        },
    },
};
use kernel::reasons;
use operations::place_name;
use protocol::{
    ActsOn, FormatId, HistoryEffect, LookId, Place, Priority, Refusal, RefusalCode, Sequence,
    VariantId,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    hash::{DefaultHasher, Hash as _, Hasher as _},
    io,
    path::PathBuf,
};

pub const FORGET: &str = "physics.forget";

#[derive(Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForgetInput {
    /// Что убрать.
    #[serde(default)]
    pub what: ForgetWhat,
    /// Согласие убрать и то, что нужно ещё кому-то: сюда кладут `question` из отказа `physics.needed_elsewhere`. Годится оно только на показанный вопрос: изменились с тех пор монтаж, файлы или
    /// те, кому они нужны, — спросят снова.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreed: Option<String>,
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
    /// Физику названного монтажа: и верную, и устаревшую, и испорченную. Нужна она и другой ветке, формату, виду или соседнему проекту — отказ с вопросом.
    #[default]
    Montage,
    /// Всё, на что больше не ссылается ни записанный проект, ни нынешняя работа, ни отмена. Так прибираются и сами после каждой записи проекта.
    Unneeded,
}

/// Монтаж, физику которого попросили убрать.
pub struct Named {
    /// Проект, в котором он лежит.
    document: Project,
    /// Он сам, каким его видно из названного места: под звуком, как его и играют.
    seen: Project,
    /// Он же по одному документу. Кому нужен файл, решают по нему: ответы служб приходят и уходят.
    plain: Project,
    knowledge: Knowledge,
    from: Place,
    agreed: Option<String>,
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
                reasons::PHYSICS_FOLDER_BUSY,
                reasons::PHYSICS_CHANGED,
                reasons::FILE_OPEN_ELSEWHERE,
                reasons::FILE_NOT_READ,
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
            ForgetWhat::Montage => ForgetErrand::Montage(Box::new(Named {
                seen: seen_from(&frozen.document, &frozen.knowledge, &from)?,
                plain: seen_from(&frozen.document, &Knowledge::default(), &from)?,
                document: frozen.document.clone(),
                knowledge: frozen.knowledge.clone(),
                agreed: input.agreed,
                from,
            })),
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

    /// Лишнее осталось лежать, и больше ничего: уберут его после следующей записи проекта.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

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
                known.ended(Some(&named.from), &removed);
                removed
            }
            ForgetErrand::Unneeded(saved) => {
                let removed = unneeded(*saved, underway);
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
        // Проект записали: рядом с ним могло остаться лишнее.
        let saved = super::recorder::fake::trial(json!({}));
        saved.brought_by(|tools, _| tools.ahead.known.physics.is_saved())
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

/// Убирает физику названного монтажа. Пока решали, что-нибудь стало другим — решают заново.
fn forget(named: &Named, underway: &Underway<'_>) -> Result<Removed, Refusal> {
    let mut removed = Removed::default();
    loop {
        let (shelf, held) = beside(underway)?;
        let place = &underway.tools().ahead.place;
        let documents = match place.documents(&held) {
            Ok(documents) => documents,
            Err(NoDocuments::Moved) => continue,
            Err(NoDocuments::Gone) => return Err(left()),
        };
        let found = Found::of(named, &shelf, &documents).map_err(|error| not_read(&error))?;
        found.is_agreed(named)?;
        let files = [found.free, found.shared].concat();
        let seen = (&held, documents.evidence);
        let is_over = remove(&files, (&shelf, seen), underway, &mut removed)?;
        // Своего могло и не быть, а папка от прошлого осталась.
        shelf.forget_empty_place();
        if is_over == Removal::Done {
            return Ok(removed);
        }
    }
}

/// Файлы названного монтажа и те, кому они нужны ещё.
struct Found {
    free: Vec<PathBuf>,
    shared: Vec<PathBuf>,
    /// Места этого проекта, которым они нужны, и соседние проекты.
    places: Vec<Place>,
    projects: Vec<String>,
}

/// Чей это документ.
#[derive(Clone, Copy)]
enum Whose<'a> {
    Variant(VariantId),
    Neighbour(&'a str),
}

impl Found {
    fn of(named: &Named, shelf: &KeptShelf, documents: &Documents) -> io::Result<Self> {
        let own = named.from.variant;
        // У своей ветки спрашивают о нынешнем виде: об этом и просили. А у остальных важно и то, что лежит в файле.
        let variants = documents.variants.iter().filter(|(id, _)| *id != own);
        let variants = variants.map(|(id, document)| (Whose::Variant(*id), document));
        let beside = documents.neighbours.iter().flat_map(|own| {
            let all = own.documents.iter().flatten();
            all.map(|document| (Whose::Neighbour(&own.name), document))
        });
        let others: Vec<_> = variants.chain(beside).collect();
        let played = MontagePhysics::of(&named.seen, &named.knowledge);
        let spoiled = played.map_or_else(|| Ok(Vec::new()), |own| shelf.spoiled_for(&own))?;
        let sorted = match MontagePhysics::of_document(&named.plain) {
            Some(montage) => {
                let others = others.iter().map(|(_, document)| *document);
                shelf.sorted_for((&montage, &named.document), others, spoiled)?
            }
            None => Sorted {
                free: spoiled,
                shared: Vec::new(),
            },
        };
        let mut found = Self {
            free: sorted.free,
            shared: Vec::new(),
            places: Vec::new(),
            projects: Vec::new(),
        };
        for shared in sorted.shared {
            found.shared.push(shared.file);
            for needing in shared.by {
                let whose = needing.document.and_then(|number| others.get(number));
                match whose.map(|(whose, _)| *whose) {
                    Some(Whose::Neighbour(name)) => found.projects.push(name.to_owned()),
                    Some(Whose::Variant(id)) => found.places.push(place_name(needing.place, id)),
                    None => found.places.push(place_name(needing.place, own)),
                }
            }
        }
        if documents.has_unclear_neighbour() && !found.free.is_empty() {
            // Что нужно такому соседу, до конца не узнать, и без спроса не убирают ничего.
            found.shared.append(&mut found.free);
            let unclear = documents.neighbours.iter();
            let unclear = unclear.filter(|own| own.may_need_more());
            found.projects.extend(unclear.map(|own| own.name.clone()));
        }
        // Ветку сверяют и такой, какой она лежит в файле, и такой, какая она сейчас.
        let mut seen = Vec::new();
        found.places.retain(|place| {
            let is_new = !seen.contains(place);
            seen.push(place.clone());
            is_new
        });
        found.projects.sort_unstable();
        found.projects.dedup();
        Ok(found)
    }

    /// Можно ли убирать. Нужное ещё кому-то убирают только с согласия, а согласие, раз уж его дали, сверяют всегда: отвечали на вопрос о других файлах — спросят снова.
    fn is_agreed(&self, named: &Named) -> Result<(), Refusal> {
        let question = self.question(named);
        match &named.agreed {
            Some(agreed) if *agreed == question => Ok(()),
            None if self.shared.is_empty() => Ok(()),
            Some(_) if self.shared.is_empty() => {
                Err(Refusal::new(RefusalCode::Conflict).because(reasons::PHYSICS_CHANGED))
            }
            _ => Err(self.refusal(question)),
        }
    }

    /// О чём спрашивают. У другого монтажа, других файлов и других хозяев вопрос другой, и прежнее согласие к нему не относится. Названо всё, что удалят: и нужное кому-то, и ничьё.
    fn question(&self, named: &Named) -> String {
        let montage = MontagePhysics::of_document(&named.plain).map(|own| own.document_print());
        let all = self.free.iter().chain(&self.shared);
        let files: Vec<_> = all.map(|file| (file, KeptShelf::size_of(file))).collect();
        let places = json!([named.from, self.places]).to_string();
        let mut asked = DefaultHasher::new();
        (montage, files, places, &self.projects).hash(&mut asked);
        format!("{:016x}", asked.finish())
    }

    fn refusal(&self, question: String) -> Refusal {
        let mut variants: Vec<_> = self.places.iter().map(|own| own.variant).collect();
        variants.dedup();
        Refusal::new(RefusalCode::Conflict)
            .because(reasons::PHYSICS_NEEDED_ELSEWHERE)
            .with("variants", json!(variants))
            .with("places", json!(self.places))
            .with("projects", json!(self.projects))
            .with("question", question)
    }
}

/// Убирает лишнее по просьбе или само, после записи проекта с этим номером. Записывают проект часто, а физику держат рядом с немногими: нет папки — ни проекта, ни соседей ради неё не читают.
fn unneeded(saved: Option<u64>, underway: &Underway<'_>) -> Result<Removed, Refusal> {
    let place = &underway.tools().ahead.place;
    let folder = place.folder();
    if folder.is_some_and(|folder| !KeptShelf::has_folder(&folder)) {
        return Ok(Removed::default());
    }
    if saved.is_none() {
        return tidy(beside(underway)?, underway);
    }
    match place.hold() {
        Ok(held) => tidy((shelf_at(&held, underway)?, held), underway),
        // Сам он другого окна не ждёт: приберётся после следующей записи, а до тех пор не загораживает дорогу тому, о чём попросит человек.
        Err(refusal) if is_folder_busy(&refusal) => Ok(Removed::default()),
        Err(refusal) => Err(refusal),
    }
}

/// Прибирает рядом с проектом: уходит то, на что больше никто не ссылается.
fn tidy((shelf, held): (KeptShelf, Hold), underway: &Underway<'_>) -> Result<Removed, Refusal> {
    // Второе окно здесь ничем не удержать, и что нужно ему, не узнать.
    if !held.is_exclusive {
        return Ok(Removed::default());
    }
    let documents = match underway.tools().ahead.place.documents(&held) {
        Ok(documents) => documents,
        // О прежнем месте спросить больше некого, а на новом приберутся после этой же записи.
        Err(NoDocuments::Moved) => return Ok(Removed::default()),
        Err(NoDocuments::Gone) => return Err(left()),
    };
    if documents.has_unclear_neighbour() {
        return Ok(Removed::default());
    }
    let seen = (&held, documents.evidence);
    let replaced = underway.tools().ahead.known.physics.replaced();
    let unneeded = shelf.unneeded(documents.all(), &replaced, &|| underway.should_stop());
    let unneeded = unneeded.map_err(|error| not_read(&error))?;
    let mut removed = Removed::default();
    // Стало что-нибудь другим — остальное подождёт следующей записи.
    remove(
        &unneeded.ok_or_else(left)?,
        (&shelf, seen),
        underway,
        &mut removed,
    )?;
    Ok(removed)
}

/// Чем кончилось удаление.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Removal {
    Done,
    /// Посреди дела стало другим то, по чему решали. Оставшееся не тронуто.
    Stale,
}

/// Удаляет по одному, и перед каждым спрашивает ядро, пускают ли ещё в эту папку и всё ли осталось, каким было, когда решали: вернуть удалённое нечем.
fn remove(
    files: &[PathBuf],
    (shelf, (held, evidence)): (&KeptShelf, (&Hold, Evidence)),
    underway: &Underway<'_>,
    removed: &mut Removed,
) -> Result<Removal, Refusal> {
    let place = &underway.tools().ahead.place;
    for file in files {
        let own = entered(underway, file)?;
        confirmed(underway)?;
        if !place.is_as_seen(held, evidence) {
            return Ok(Removal::Stale);
        }
        // Диск отвечает и на это. Дальше — только само удаление.
        underway.last_word()?;
        let gone = KeptShelf::remove(&[own]);
        removed.files += gone.map_err(|lost| not_removed(&lost))?;
    }
    entered_folder(underway, &held.folder)?;
    confirmed(underway)?;
    removed.abandoned += shelf.sweep();
    Ok(Removal::Done)
}
