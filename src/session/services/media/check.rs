//! `media.source.check`: те ли ещё файлы, из которых собран проект.
//!
//! Пока проект открыт, за файлами смотрят, и подмену видно сразу. А закрытый проект помнит только примету каждого файла, и сверяют её, когда его открыли. Примета другая —
//! файл перечитывают и говорят о нём так же, как о подменённом на глазах: [`renew`](super::renew).
//!
//! У старых проектов примет нет. Тогда файл читают целиком: длина и потоки те же — примету дописывают молча, другие — значит, и файл другой.
use super::{
    known_files::{Checked, KnownFiles},
    renew::{Read, sources_of},
};
use crate::{
    editor::EditorCommand,
    model::{
        ids::MediaId,
        knowledge::Knowledge,
        media::MediaSource,
        per_row::Whereabouts,
        project::{Place, Project},
    },
    session::{
        services::relink::examined,
        works::{
            craft::{
                About, Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered,
                SignsOfLife, Wanted,
            },
            standing::Situation,
            underway::Underway,
        },
    },
};
use document::{file_stamp::ContentMark, model::media::MediaContentKey};
use kernel::{Frozen, WhileInHand};
use protocol::{ActsOn, HistoryEffect, ObjectId, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    hash::{DefaultHasher, Hash, Hasher as _},
    path::{Path, PathBuf},
};

pub const CHECK: &str = "media.source.check";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckInput {
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

pub struct CheckErrand {
    frozen: Frozen,
    sources: Vec<MediaId>,
}

/// Что нашли об одном источнике.
struct Finding {
    media: MediaId,
    content: MediaContentKey,
    path: PathBuf,
    checked: Checked,
}

pub(super) struct Check;

impl Craft for Check {
    type Input = CheckInput;
    type Errand = CheckErrand;

    fn described(&self) -> Described {
        Described {
            id: CHECK,
            summary: "Сверяет файлы источников с тем, что о них помнит проект: размер и отпечаток содержимого. Служба делает это сама, когда проект открыли. Итог: `same` — сколько \
                      файлов на месте и те же, `changed` — источники, у которых под прежним именем лежит другой файл (его тут же перечитает `media.source.renew`), `unread` — источники, \
                      чей файл не прочесть. Старому проекту, который отпечатков ещё не знает, их дописывают; шага отмены у этого нет.",
            doing: "Checking the project’s files",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly, Right::ReadFiles],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[],
        }
    }

    fn variant_of(&self, input: &CheckInput) -> Option<VariantId> {
        input.variant
    }

    fn order(&self, _: CheckInput, asking: &Asking<'_>) -> Result<Ordered<CheckErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let sources = frozen.document.media_sources().iter();
        let sources = sources.filter(|source| source.asset_path().is_some());
        let sources = sources.map(MediaSource::id).collect();
        let errand = CheckErrand {
            frozen: frozen.clone(),
            sources,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Одна работа на ветку, сколько бы файлов в ней ни было, и не раньше, чем на каждый посмотрели: иначе их вышло бы столько же, сколько файлов. Пропавший не сверяют: вернётся — его
    /// прочтут и так.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, CheckErrand>> {
        let media = &now.memory.media;
        let sources = sources_of(now);
        let records: Vec<_> = sources
            .iter()
            .map(|own| (own.record(), own.source.content_mark()))
            .collect();
        let unchecked = media.files.unchecked(now.open.project, &records);
        // Файл у веток общий. Прочла его первая — второй останется дописать примету.
        let mut taken = HashSet::new();
        let mut batches = BTreeMap::<VariantId, (&Frozen, Vec<MediaId>)>::new();
        for (own, is_unchecked) in sources.iter().zip(unchecked) {
            if !is_unchecked || !taken.insert(own.record()) {
                continue;
            }
            match media.pages.whereabouts(own.path) {
                Whereabouts::Unknown => return Vec::new(),
                Whereabouts::Nowhere => {}
                Whereabouts::At(_) => {
                    let batch = batches.entry(own.frozen.variant);
                    let (_, batch) = batch.or_insert_with(|| (own.frozen, Vec::new()));
                    batch.push(own.source.id());
                }
            }
        }
        let wanted = batches.into_values().map(|(frozen, sources)| {
            Wanted::new(key_of(frozen, &sources), move || {
                let errand = CheckErrand {
                    frozen: frozen.clone(),
                    sources,
                };
                Ordered::ahead(frozen.clone(), errand)
            })
        });
        wanted.collect()
    }

    /// Какой-нибудь источник убрали или прочли заново — остальные сверят без него.
    fn inputs(&self, errand: &CheckErrand, document: &Project, _: &Knowledge) -> Inputs {
        let sources = errand.sources.iter();
        let sources: Vec<_> = sources
            .filter_map(|own| document.media_source(*own))
            .collect();
        let marks = sources.iter().map(|source| {
            let mark = source.content_mark().map(|mark| mark.to_string());
            (format!("mark:{}", source.id().value()), print_of(&mark))
        });
        Inputs::of(marks).with_files(sources.iter().copied())
    }

    fn make(&self, errand: &CheckErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let files = underway.tools().media.memory.files.clone();
        let (document, project) = (&errand.frozen.document, errand.frozen.project);
        let (mut found, mut unread, mut marks) = (Vec::new(), Vec::new(), Vec::new());
        for media in &errand.sources {
            underway.step();
            let source = document.media_source(*media);
            let Some((source, path)) = source.and_then(|own| Some((own, own.asset_path()?))) else {
                continue;
            };
            let path = PathBuf::from(path);
            let content = source.content_key();
            let is_unknown = source.content_mark().is_none();
            let checked = match files.checked(content, &path) {
                // Другая ветка его уже прочла.
                Some(Checked::Same(mark)) if is_unknown => Some(Checked::Same(mark)),
                _ => check(document, source, &files, underway)?,
            };
            let Some(checked) = checked else {
                unread.push(*media);
                continue;
            };
            if let Checked::Same(mark) = checked
                && is_unknown
            {
                marks.push((*media, mark));
            }
            found.push(Finding {
                media: *media,
                content,
                path,
                checked,
            });
        }
        let told = told(&found, unread);
        let found = found.into_iter();
        let found: Vec<_> = found
            .map(|own| ((own.content, own.path), own.checked))
            .collect();
        if marks.is_empty() {
            files.are_checked(project, found);
            return Ok(Made::told(told));
        }
        let remember = move || files.are_checked(project, found.iter().cloned());
        Ok(Made::edit(recognizing(marks, remember, told)))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        use crate::session::works::{fake, proof, proof_kinds as kinds};
        let (film, ..) = fake::spoken_film();
        let input = CheckInput {
            variant: Some(VariantId::MAIN),
        };
        let lacks = [
            kinds::PICTURE,
            kinds::NOTES,
            kinds::BESIDE_THE_FILM,
            kinds::SWAPPED_FILE,
            kinds::DRESSED_CLIPS,
            kinds::SPEECH,
            &[kinds::ANSWERS],
        ];
        proof::Stage::of(film, json!(input), lacks)
    }
}

/// По каким файлам какой ветки. Набор стал другим — и дело другое.
fn key_of(frozen: &Frozen, sources: &[MediaId]) -> String {
    let sources = sources.iter();
    let sources = sources.filter_map(|media| frozen.document.media_source(*media));
    let sources: Vec<_> = sources
        .map(|source| (source.content_key(), source.asset_path()))
        .collect();
    format!("{}/{:016x}", frozen.variant.0, print_of(&sources))
}

fn print_of(own: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    own.hash(&mut hasher);
    hasher.finish()
}

/// `None` — до файла не дойти, и запоминать тут нечего.
fn check(
    document: &Project,
    source: &MediaSource,
    files: &KnownFiles,
    underway: &Underway<'_>,
) -> Result<Option<Checked>, Refusal> {
    let path = source.asset_path().unwrap_or_default();
    let real = match underway.enter(Right::ReadFiles, path) {
        Ok(real) => real,
        Err(refusal) if underway.should_stop() || is_about_rights(&refusal) => return Err(refusal),
        Err(_) => return Ok(None),
    };
    if let Some(known) = source.content_mark() {
        return Ok(Some(compared(known, real.as_path())));
    }
    let report = match examined(&real, underway) {
        Ok((_, examined)) => examined.report,
        Err(refusal) if underway.should_stop() => return Err(refusal),
        // Каким он был, не знали: не сказать и того, что он другой.
        Err(_) => return Ok(Some(Checked::Unclear)),
    };
    let before = files.length_of(source.content_key());
    let before = before.unwrap_or_else(|| source.duration());
    let (_, renewal) = Read::of(&report).about(document, source, before);
    let mark = report.content().ok().and_then(|content| content.mark());
    Ok(Some(match mark {
        // Примету снимают с самого файла. Нет её — файл успели убрать, и судить не о чем.
        None => Checked::Unclear,
        Some(_) if renewal.is_another_file() => Checked::Other,
        Some(mark) => Checked::Same(mark),
    }))
}

/// Просит тот, кого к этому файлу не пускают. Промолчать нельзя: он счёл бы файл испорченным, а владельцу в этот миг задан вопрос.
fn is_about_rights(refusal: &Refusal) -> bool {
    matches!(
        refusal.code,
        RefusalCode::Forbidden | RefusalCode::NeedsConfirmation
    )
}

fn compared(known: ContentMark, path: &Path) -> Checked {
    // Почти всегда довольно размера, и файла ради него не открывают.
    let size = fs::metadata(path).map(|facts| facts.len());
    if size.is_ok_and(|size| size != known.size()) {
        return Checked::Other;
    }
    match ContentMark::at(path) {
        Some(mark) if mark == known => Checked::Same(mark),
        Some(_) => Checked::Other,
        None => Checked::Unclear,
    }
}

fn told(found: &[Finding], mut unread: Vec<MediaId>) -> Map<String, Value> {
    let (mut same, mut changed) = (0, Vec::new());
    for own in found {
        match own.checked {
            Checked::Same(_) => same += 1,
            Checked::Other => changed.push(own.media),
            Checked::Unclear => unread.push(own.media),
        }
    }
    let names = |own: Vec<MediaId>| {
        let names = own.into_iter().map(|media| ObjectId::Media(media.value()));
        json!(names.collect::<Vec<_>>())
    };
    Map::from_iter([
        ("same".to_owned(), json!(same)),
        ("changed".to_owned(), names(changed)),
        ("unread".to_owned(), names(unread)),
    ])
}

/// Дописывает приметы источникам, которые их ещё не знали.
fn recognizing(
    marks: Vec<(MediaId, ContentMark)>,
    remember: impl Fn() + Send + 'static,
    told: Map<String, Value>,
) -> Edit {
    Edit {
        place: Place::MAIN,
        // Ни жесту, ни показу примета не мешает: её никто не видит.
        while_in_hand: WhileInHand::GoesBeside,
        completes: None,
        told: Box::new(move |_| {
            // Вместе с правкой, не раньше: увидят, что файл сверен, а приметы у источника нет, — закажут ещё раз.
            remember();
            told.clone()
        }),
        last_look: Box::new(|| Ok(())),
        commands: Box::new(move |batch| {
            for (media, mark) in &marks {
                let (media, mark) = (*media, *mark);
                batch.take(EditorCommand::RecognizeMediaSource { media, mark })?;
            }
            Ok(())
        }),
    }
}
