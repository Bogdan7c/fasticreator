//! `media.source.renew`: файл переписали под прежним именем, и проект узнаёт, что в нём теперь.
//!
//! За файлами библиотеки служба следит сама и берётся за дело, когда какой-нибудь перестал меняться и стоит уже другим. Посчитанное по прежнему — волна, картинки, чистый голос, речь — с этого
//! мига не о нём: у записи библиотеки новая ревизия, а всё это помнят по ней.
//!
//! Клипы не двигают и не режут, даже если файл стал короче: недостающее пусто, а человеку об этом говорят. Отменить такое нельзя, и в историю оно не ложится: файл переписал не тот, кто жмёт
//! `Ctrl+Z`.
use super::known_files::KnownFiles;
use crate::{
    editor::EditorCommand,
    engine::ports::input,
    media::SourceReport,
    model::{
        ids::MediaId,
        knowledge::Knowledge,
        media::{FileContent, MediaKind, MediaSource},
        project::{Place, Project},
        time::Time,
    },
    session::{
        services::relink::{examined, version_of},
        works::{
            craft::{
                About, Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered,
                SignsOfLife, Wanted,
            },
            standing::Situation,
            tools::Memory,
            tools::{Examined, FileLook},
            underway::Underway,
        },
    },
};
use document::model::media::MediaContentKey;
use kernel::{Frozen, WhileInHand, reasons};
use operations::{
    reasons::MEDIA_NOT_FOUND,
    wire::{
        Around,
        ids::{Numbered as _, Ref},
    },
};
use protocol::{ActsOn, HistoryEffect, ObjectId, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

pub const RENEW: &str = "media.source.renew";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenewInput {
    /// Источник из библиотеки.
    media: Ref<MediaId>,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

pub struct RenewErrand {
    media: MediaId,
    /// Путь, каким его знает документ.
    path: String,
}

/// Какой стала длина файла. Меньше кадра не в счёт: после пересохранения она часто расходится на считаные отсчёты, и на монтаже этого не видно.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LengthIs {
    #[default]
    Same,
    Shorter,
    Longer,
}

impl LengthIs {
    fn of(before: Time, now: Time, frame: Time) -> Self {
        let (longer, frame) = (now.ticks() - before.ticks(), frame.ticks());
        if longer < -frame {
            Self::Shorter
        } else if longer > frame {
            Self::Longer
        } else {
            Self::Same
        }
    }
}

/// Что стало с файлом. Из этого же складывается итог работы.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Renewal {
    media: ObjectId,
    /// Ревизия файла у этого источника: по ней видно, не сменился ли он ещё раз.
    #[serde(default)]
    pub version: u64,
    /// Сколько секунд материала было в прежнем файле. У картинки своей длины нет.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length_before: Option<f64>,
    /// И сколько в нынешнем.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    pub length_is: LengthIs,
    /// Сколько клипов берут материал дальше его конца.
    #[serde(default)]
    pub clips_past_end: usize,
    /// Каких потоков в файле больше нет: `video`, `audio`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<String>,
    /// Почему о файле ничего не узнали: он не читается или стал совсем другим. Источник тогда описан по-прежнему.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

impl Renewal {
    /// Итог работы этой службы.
    pub fn told(told: &Value) -> Option<Self> {
        Self::deserialize(told).ok()
    }

    pub fn media(&self) -> Option<MediaId> {
        MediaId::of_name(&self.media)
    }

    /// Совсем ли это другой файл, насколько об этом можно судить без приметы.
    pub(super) fn is_another_file(&self) -> bool {
        let is_other_kind = self.problem.as_deref() == Some(reasons::MEDIA_OTHER_KIND);
        self.length_is != LengthIs::Same || !self.lost.is_empty() || is_other_kind
    }
}

/// Что прочли в файле.
pub(super) struct Read {
    content: Result<FileContent, String>,
    is_still: bool,
}

impl Read {
    pub(super) fn of(report: &SourceReport) -> Self {
        Self {
            // Файл без длины или без потоков прочитался, а материала в нём нет.
            content: report
                .content()
                .map_err(|_| reasons::MEDIA_FILE_UNREADABLE.to_owned()),
            is_still: report.is_still(),
        }
    }

    /// Каким файл стал для этого источника и что об этом сказать.
    pub(super) fn about(
        &self,
        document: &Project,
        source: &MediaSource,
        length_before: Time,
    ) -> (Option<FileContent>, Renewal) {
        let mut renewal = Renewal {
            media: ObjectId::Media(source.id().value()),
            version: 0,
            length_before: (!source.is_still()).then(|| length_before.as_secs_f64()),
            length: None,
            length_is: LengthIs::Same,
            clips_past_end: 0,
            lost: Vec::new(),
            problem: None,
        };
        let content = match &self.content {
            // Клипы видео и картинки устроены по-разному: одно на место другого не ставят.
            Ok(_) if self.is_still != source.is_still() => {
                Err(reasons::MEDIA_OTHER_KIND.to_owned())
            }
            content => content.clone(),
        };
        let content = match content {
            Ok(content) => content,
            Err(problem) => {
                renewal.problem = Some(problem);
                return (None, renewal);
            }
        };
        let (had, has) = (source.streams(), content.streams());
        let lost = [
            (MediaKind::Video, had.video && !has.video),
            (MediaKind::Audio, had.audio && !has.audio),
        ];
        let lost = lost.into_iter().filter(|(_, is_lost)| *is_lost);
        renewal.lost = lost.map(|(kind, _)| name_of(kind).to_owned()).collect();
        if !self.is_still {
            let (length, frame) = (content.duration(), frame_of(document));
            renewal.length = Some(length.as_secs_f64());
            renewal.length_is = LengthIs::of(length_before, length, frame);
            renewal.clips_past_end = clips_past(document, source.id(), length);
        }
        (Some(content), renewal)
    }
}

const fn name_of(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Video => "video",
        MediaKind::Audio => "audio",
    }
}

fn frame_of(document: &Project) -> Time {
    document.settings().frame_rate().frame_duration()
}

/// Сколько клипов берут материал дальше этого места, хотя бы на кадр.
fn clips_past(document: &Project, media: MediaId, end: Time) -> usize {
    let frame = frame_of(document);
    let clips = document.clips_everywhere();
    let clips = clips.filter(|clip| clip.media_source() == Some(media));
    clips
        .filter(|clip| clip.source_range().end().ticks() > end.ticks() + frame.ticks())
        .count()
}

fn refused(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reason)
}

/// Источник, у которого есть файл.
pub(super) struct SourceFile<'a> {
    pub frozen: &'a Frozen,
    pub source: &'a MediaSource,
    pub path: &'a Path,
}

impl<'a> SourceFile<'a> {
    /// Какая запись библиотеки о каком файле говорит.
    pub fn record(&self) -> (MediaContentKey, &'a Path) {
        (self.source.content_key(), self.path)
    }
}

/// Все источники с файлами во всех ветках. Сначала — той, на которую смотрят.
pub(super) fn sources_of<'a>(now: &Situation<'a>) -> Vec<SourceFile<'a>> {
    let mut documents: Vec<&Frozen> = now.open.documents.iter().collect();
    documents.sort_by_key(|own| own.variant != now.open.shown);
    let sources = documents.into_iter().flat_map(|frozen| {
        let sources = frozen.document.media_sources().iter();
        sources.filter_map(move |source| {
            let path = Path::new(source.asset_path()?);
            Some(SourceFile {
                frozen,
                source,
                path,
            })
        })
    });
    sources.collect()
}

pub(super) struct Renew;

impl Craft for Renew {
    type Input = RenewInput;
    type Errand = RenewErrand;

    fn described(&self) -> Described {
        Described {
            id: RENEW,
            summary: "Перечитывает файл источника, который переписали под прежним именем. Посчитанное по прежнему файлу — волна, картинки, чистый голос, речь — больше к нему не относится. \
                      Клипы остаются на местах и своей длины, даже если файл стал короче. Служба следит за файлами проекта и берётся за это сама. Итог: `version` — ревизия файла, \
                      `length_before` и `length` — секунды, `length_is` — `same`, `shorter` или `longer` (меньше кадра не в счёт), `clips_past_end` — сколько клипов берут больше, чем в \
                      нём есть, `lost` — какие потоки пропали (`video`, `audio`), `problem` — почему не прочли: тогда источник описан по-прежнему. Шага отмены нет: прежнего файла она \
                      не вернёт.",
            doing: "Reading a changed file",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly, Right::ReadFiles],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                MEDIA_NOT_FOUND,
                reasons::MEDIA_NO_FILE,
                reasons::MEDIA_FILE_MISSING,
                reasons::MEDIA_FILE_CHANGED,
            ],
        }
    }

    fn variant_of(&self, input: &RenewInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: RenewInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<RenewErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let media = input::field(input.media, &around, "media")?;
        let source = frozen.document.media_source(media);
        let path = source.and_then(MediaSource::asset_path);
        let path = path.ok_or_else(|| refused(reasons::MEDIA_NO_FILE).in_field("media"))?;
        let path = path.to_owned();
        Ok(Ordered::about(frozen, RenewErrand { media, path }))
    }

    /// За каждую перемену берутся один раз. Пока файл пишут, он меняется без конца, и наблюдатель о нём молчит.
    fn wanted<'a>(&'a self, now: &Situation<'a>) -> Vec<Wanted<'a, RenewErrand>> {
        let sources = sources_of(now);
        let paths: BTreeSet<PathBuf> = sources.iter().map(|own| own.path.to_owned()).collect();
        let media = &now.memory.media;
        let every = now.settings.media.files_checked_every;
        media.pages.follow(RENEW, paths, every);
        let records: Vec<_> = sources.iter().map(SourceFile::record).collect();
        let stood = |path| media.pages.stood(path);
        let changed = media.files.changed(now.open.project, &records, stood);
        let wanted = sources.into_iter().zip(changed);
        let wanted = wanted.filter_map(|(own, change)| {
            let SourceFile { frozen, source, .. } = own;
            let path = source.asset_path()?;
            let (variant, media) = (frozen.variant.0, source.id());
            let key = format!("{variant}/{}/{}@{path}", media.name(), change?);
            Some(Wanted::new(key, move || {
                let path = path.to_owned();
                Ordered::ahead(frozen.clone(), RenewErrand { media, path })
            }))
        });
        wanted.collect()
    }

    /// О ходе такой работы не спрашивают: источник описан по-прежнему, пока файл не сменится снова.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Источник убрали, нашли ему другой файл или уже перечитали этот — работа опоздала.
    fn inputs(&self, errand: &RenewErrand, document: &Project, _: &Knowledge) -> Inputs {
        Inputs::default().with_files(document.media_source(errand.media))
    }

    fn make(&self, errand: &RenewErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let tools = underway.tools();
        let files = tools.media.memory.files.clone();
        let path = PathBuf::from(&errand.path);
        // Раньше чтения: сменится файл посреди него — его прочтут ещё раз.
        let changes = files.changes_of(&path);
        let (read, look) = read(errand, underway)?;
        // Раньше, чем о новом файле узнает документ: по нему тут же спросят, что готово.
        tools.ahead.known.file_is_replaced(&path);
        Ok(Made::edit(edit(
            errand.media,
            (read, look),
            Seen {
                files,
                path,
                changes,
            },
        )))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        use crate::session::works::{fake, proof, proof_kinds as kinds};
        use operations::wire::Wire as _;
        let (film, media, _) = fake::spoken_film();
        let input = RenewInput {
            media: Ref::write(&media),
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
        proof::Stage::of(film, json!(input), lacks).brought_by(super::fake::rewrites_files)
    }
}

/// Читает файл. Не прочёлся — это тоже ответ: прежнего под этим именем всё равно нет. А пропал он — ответа нет, и ждут, пока вернётся.
fn read(
    errand: &RenewErrand,
    underway: &Underway<'_>,
) -> Result<(Read, Option<FileLook>), Refusal> {
    let real = underway.enter(Right::ReadFiles, &errand.path)?;
    match examined(&real, underway) {
        Ok((_, Examined { report, look })) => Ok((Read::of(&report), Some(look))),
        Err(refusal) if underway.should_stop() => Err(refusal),
        Err(refusal) if refusal.reason.as_deref() == Some(reasons::MEDIA_FILE_MISSING) => {
            Err(refusal)
        }
        Err(refusal) => {
            let why = refusal.reason.map(String::from);
            let why = why.unwrap_or_else(|| reasons::MEDIA_FILE_UNREADABLE.to_owned());
            let read = Read {
                content: Err(why),
                is_still: false,
            };
            Ok((read, None))
        }
    }
}

/// Где и после какой перемены читали.
struct Seen {
    files: KnownFiles,
    path: PathBuf,
    changes: u64,
}

fn edit(media: MediaId, (read, look): (Read, Option<FileLook>), seen: Seen) -> Edit {
    // Пакет собирают не один раз, и рассказывают о том, что вышло в последний.
    let last = Arc::<Mutex<Option<Renewal>>>::default();
    let laid = Arc::clone(&last);
    let length = read.content.as_ref().ok().map(|own| own.duration());
    let files = seen.files.clone();
    Edit {
        place: Place::MAIN,
        // Файл сменился сам по себе: жесту он не мешает, и `Escape` прежнего не вернёт.
        while_in_hand: WhileInHand::GoesBeside,
        completes: None,
        told: Box::new(move |document| {
            let renewal = last.lock().unwrap_or_else(PoisonError::into_inner).clone();
            let source = document.media_source(media);
            let Some((mut renewal, source)) = renewal.zip(source) else {
                return Map::new();
            };
            let read = (seen.changes, length);
            seen.files.is_read(source.content_key(), &seen.path, read);
            renewal.version = version_of(source);
            match json!(renewal) {
                Value::Object(told) => told,
                _ => Map::new(),
            }
        }),
        // Прочитали один файл, а на диске уже следующий: о нём скажут отдельно.
        last_look: Box::new(move || {
            let is_same = look.as_ref().is_none_or(FileLook::is_same);
            is_same
                .then_some(())
                .ok_or_else(|| refused(reasons::MEDIA_FILE_CHANGED))
        }),
        commands: Box::new(move |batch| {
            let document = batch.document()?;
            let source = document.media_source(media);
            let source = source.ok_or_else(|| refused(MEDIA_NOT_FOUND))?;
            let before = files.length_of(source.content_key());
            let before = before.unwrap_or_else(|| source.duration());
            let (found, renewal) = read.about(document, source, before);
            // Каким файл был, проект не помнит, и отличий не видно: вернулся тот же. Примету дописывают раньше, чем сказать о чтении, иначе выйдет, что его подменили.
            let is_unknown = source.content_mark().is_none() && !renewal.is_another_file();
            let mark = found.as_ref().and_then(FileContent::mark);
            if let Some(mark) = mark.filter(|_| is_unknown) {
                batch.take(EditorCommand::RecognizeMediaSource { media, mark })?;
            }
            batch.take(EditorCommand::RenewMediaSource { media, found })?;
            *laid.lock().unwrap_or_else(PoisonError::into_inner) = Some(renewal);
            Ok(())
        }),
    }
}
