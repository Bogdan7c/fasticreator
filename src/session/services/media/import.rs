//! `media.import`: файлы человека становятся материалом проекта.
//!
//! На файл — своя работа и своя запись истории: один не прочитался — остальные лягут, лёг первый — им уже можно пользоваться. Чем файл станет, решает служба, а не
//! тот, кто просит: рисунок — графикой, таблица — таблицей, остальное — источником. Файл, который в проекте уже есть, второй раз не ложится, и отказом это не зовут.
#[cfg(test)]
use super::wishes::picture_of;
use super::{
    files_input::NamedFile,
    pages::{CHANGED, drawings::Drawings, importing::page_from, tables::Tables},
    under_import::{Track, UnderImport},
    unfinished::{ShownVoice, another_is_there},
    wishes::{Wish, Wishes},
};
use crate::{
    drawings::is_drawing,
    editor::{DocumentChange, EditorCommand, ParticlesEdit},
    engine::ports::input,
    model::{
        ids::{ClipId, MediaId},
        knowledge::Knowledge,
        project::{Place, Project, SequenceId},
        simulation::ParticlePicture,
    },
    session::{
        services::relink::examined,
        works::{
            craft::{
                About, Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered,
                SignsOfLife, Telling, Yields,
            },
            tools::{Examined, Memory},
            underway::Underway,
        },
    },
};
use kernel::{Over, Reading, ReadingAsked, RealPath, WhileInHand, reasons};
use media_engine::recording::{RecordingSign, is_recording};
use operations::{
    reasons::{CLIP_NOT_FOUND, MEDIA_PATH_EMPTY},
    wire::{
        Around, Wire as _,
        ids::{Numbered as _, Ref},
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::{
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};
use template_file::is_template;

pub const IMPORT: &str = "media.import";
/// Чтение о том, что ввозят и что не вышло.
const UNDERWAY: &str = "media.imports";
/// Под каким именем в ответе лежит источник.
const MEDIA: &str = "media";
/// Под каким именем лежит клип, которому нужна картинка.
const FOR: &str = "for";

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaImportInput {
    /// Полные пути. На каждый файл — своя работа, в том же порядке: один не прочитался — остальные лягут всё равно.
    paths: Vec<String>,
    /// Клип частиц, которому картинка из файла нужна сразу: источник и правка частиц лягут одним шагом. Файл тогда один.
    #[serde(default, rename = "for", skip_serializing_if = "Option::is_none")]
    particles: Option<Ref<ClipId>>,
    /// Приметы записей голоса из итога `voice.restore`: по одной на путь, в том же порядке. Под именем лежит уже другая запись — отказ `voice.another_recording`. Не названы — берут то, что лежит.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[schemars(with = "Vec<String>")]
    signs: Vec<RecordingSign>,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

impl MediaImportInput {
    /// Та же просьба от своего кода.
    pub fn of(paths: Vec<String>, particles: Option<ClipId>, variant: VariantId) -> Self {
        Self {
            paths,
            particles: particles.map(|clip| Ref::write(&clip)),
            signs: Vec::new(),
            variant: Some(variant),
        }
    }

    /// Возвращённая запись голоса: эта самая, а не то, что окажется под её именем.
    pub fn of_voice(voice: ShownVoice, variant: VariantId) -> Self {
        Self {
            signs: vec![voice.sign],
            ..Self::of(vec![voice.file], None, variant)
        }
    }

    fn one_by_one(self) -> Vec<Self> {
        let is_picture = self.particles.is_some();
        let is_signed_wrong = !self.signs.is_empty() && self.signs.len() != self.paths.len();
        if (is_picture && self.paths.len() > 1) || is_signed_wrong {
            // Картинка у частиц одна, а примет столько же, сколько файлов: такую просьбу не делят, и отказ получает она вся.
            return vec![self];
        }
        let mut signs = self.signs.into_iter();
        let each = self.paths.into_iter().map(|path| Self {
            paths: vec![path],
            particles: self.particles.clone(),
            signs: signs.next().into_iter().collect(),
            variant: self.variant,
        });
        each.collect()
    }
}

/// Источник из рассказа о работе. `None` — файл стал не источником.
pub fn media_in(told: &Value) -> Option<MediaId> {
    MediaId::of_name(&told.get(MEDIA)?.as_str()?.parse().ok()?)
}

pub struct ImportErrand {
    file: NamedFile,
    /// Какую запись голоса видел просящий.
    seen: Option<RecordingSign>,
    /// Кому картинка нужна сразу.
    particles: Option<Wish>,
    track: Track,
}

#[derive(Default)]
pub(super) struct Import {
    under_import: UnderImport,
    wishes: Wishes,
}

/// Монтаж, в котором стоит этот клип.
fn sequence_with(document: &Project, clip: ClipId) -> Option<SequenceId> {
    let compounds = document.compounds().iter();
    let inner = compounds.map(|own| SequenceId::Compound(own.id()));
    let mut all = std::iter::once(SequenceId::Root).chain(inner);
    all.find(|sequence| {
        let montage = document.montage(*sequence);
        montage.is_some_and(|montage| montage.clips().any(|own| own.id() == clip))
    })
}

fn refused(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reason)
}

impl Craft for Import {
    type Input = MediaImportInput;
    type Errand = ImportErrand;

    fn described(&self) -> Described {
        Described {
            id: IMPORT,
            summary: "Ввозит файлы в проект. На файл — своя работа и свой шаг отмены. Видео, звук и картинки становятся источниками (`media`), рисунки SVG — \
                      графикой (`graphic`), таблицы — таблицами (`table`): чем стал файл, видно по имени в итоге. Файл, который уже в проекте, второй раз не \
                      ложится: `changed` тогда `false`, а номер назван. Картинка для частиц названа вместе с ними: `for`; нет его — за это время для них выбрали другую, и файл остался \
                      просто источником. Шаблоны графики кладут на полку: `shelf.import`.",
            doing: "Adding files",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly, Right::ReadFiles],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: &[
                CLIP_NOT_FOUND,
                MEDIA_PATH_EMPTY,
                reasons::MEDIA_ONE_PICTURE,
                reasons::MEDIA_NOT_A_PICTURE,
                reasons::MEDIA_IS_TEMPLATE,
                reasons::MEDIA_FILE_MISSING,
                reasons::MEDIA_FILE_CLOSED,
                reasons::MEDIA_NOT_A_FILE,
                reasons::MEDIA_FILE_TOO_LARGE,
                reasons::MEDIA_FILE_CHANGED,
                reasons::MEDIA_FILE_UNREADABLE,
                reasons::VOICE_ANOTHER_RECORDING,
                reasons::ENGINE_FAILED,
                reasons::DRAWING_UNREADABLE,
                reasons::TABLE_IS_WORKBOOK,
                reasons::TABLE_UNREADABLE,
            ],
        }
    }

    fn variant_of(&self, input: &MediaImportInput) -> Option<VariantId> {
        input.variant
    }

    fn yields(&self) -> Yields<MediaImportInput> {
        Yields::Many(MediaImportInput::one_by_one)
    }

    fn order(
        &self,
        input: MediaImportInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<ImportErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let particles = input.particles;
        let particles = particles.map(|clip| input::field(clip, &around, FOR));
        let particles = particles.transpose()?;
        let particles = particles.map(|clip| {
            let sequence = sequence_with(&frozen.document, clip);
            let place = sequence.map(|sequence| (clip, sequence));
            place.ok_or_else(|| {
                let refusal = Refusal::new(RefusalCode::NotFound).because(CLIP_NOT_FOUND);
                refusal.in_field(FOR)
            })
        });
        let particles = particles.transpose()?;
        if particles.is_some() && input.paths.len() > 1 {
            return Err(refused(reasons::MEDIA_ONE_PICTURE).in_field("paths"));
        }
        if input.signs.len() > 1 || (!input.signs.is_empty() && input.paths.len() != 1) {
            return Err(Refusal::new(RefusalCode::Malformed).in_field("signs"));
        }
        let file = NamedFile::sole(input.paths)?;
        let name = particles.map(|(clip, _)| clip.name().to_string());
        let track = self.under_import.track(&file.0, name, &frozen);
        // Последней просьба становится, когда ей уже не откажут: иначе она отменила бы прежнюю зря.
        let particles = particles.map(|place| self.wishes.wish(asking, &frozen, place));
        let errand = ImportErrand {
            file,
            seen: input.signs.into_iter().next(),
            particles,
            track,
        };
        Ok(Ordered::about(frozen, errand))
    }

    fn marked_when_over(&self, errand: &ImportErrand) -> Option<Over> {
        Some(errand.track.over())
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Сам файл ни до чего в документе не касается: есть ли он уже в проекте, смотрят, когда он ложится. А частицы, которым нужна картинка, обязаны дожить.
    fn inputs(&self, errand: &ImportErrand, document: &Project, _: &Knowledge) -> Inputs {
        let Some(Wish { clip, sequence, .. }) = errand.particles else {
            return Inputs::none("новый источник ни на что в документе не смотрит");
        };
        let is_there = sequence_with(document, clip) == Some(sequence);
        Inputs::of([(clip.name().to_string(), u64::from(is_there))])
    }

    /// Картинка частиц. Выбрали её тем временем рукой — такой она и останется, а файл станет просто источником: итог называет клип, только если картинка досталась ему.
    #[cfg(test)]
    fn keeps(&self, errand: &ImportErrand, document: &Project, _: &Knowledge) -> Option<u64> {
        use std::hash::{DefaultHasher, Hash as _, Hasher as _};
        let wish = errand.particles.as_ref()?;
        let mut hasher = DefaultHasher::new();
        format!("{:?}", picture_of(document, wish.sequence, wish.clip)).hash(&mut hasher);
        Some(hasher.finish())
    }

    fn make(&self, errand: &ImportErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        errand.track.is_read();
        let made = becoming(errand).and_then(|what| match what {
            Becomes::Drawing => page_from::<Drawings>(&errand.file, underway),
            Becomes::Table => page_from::<Tables>(&errand.file, underway),
            Becomes::Source => {
                let real = underway.enter(Right::ReadFiles, &errand.file.0)?;
                let file = real.as_path();
                // Труба без пишущего держала бы поток работы вечно: до открытия дело не дойдёт.
                if file.exists() && !file.is_file() {
                    return Err(refused(reasons::MEDIA_NOT_A_FILE).in_field("paths"));
                }
                source_from(&real, errand, underway)
            }
        });
        made.inspect_err(|refusal| {
            // Работу бросили — о файле это не говорит ничего.
            if !underway.should_stop() {
                errand.track.has_failed(refusal);
            }
        })
    }

    fn readings(&self) -> Vec<Telling> {
        vec![Telling {
            id: UNDERWAY,
            summary: "Файлы, которые ввозят прямо сейчас, и те, что не прочитались: путь, состояние и причина. О неудаче помнят, пока тот же файл не попросят \
                      снова. То, что уже легло, — в библиотеке.",
            input: json!({ "type": "object", "properties": {}, "additionalProperties": false }),
            output: json!({
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        FOR: { "type": "string", "description": "Клип частиц, которому файл нужен картинкой." },
                        "state": { "enum": ["waiting", "reading", "failed"] },
                        "refusal": { "type": "object", "description": "Почему не вышло." },
                    },
                },
            }),
            rights: &[Right::ReadContent],
            acts_on: ActsOn::OneVariant,
            refusals: &[],
        }]
    }

    fn read(&self, asked: &ReadingAsked<'_>, _: &Memory) -> Result<Reading, Refusal> {
        Ok(Reading {
            items: self.under_import.told(&asked.frozen),
            next: None,
        })
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_media_import()
    }
}

/// Чем станет файл.
enum Becomes {
    Drawing,
    Table,
    Source,
}

/// Судит по имени: внутрь смотрят потом.
fn becoming(errand: &ImportErrand) -> Result<Becomes, Refusal> {
    let name = Path::new(errand.file.0.as_str());
    if is_template(name) {
        return Err(refused(reasons::MEDIA_IS_TEMPLATE).in_field("paths"));
    }
    let what = if is_drawing(name) {
        Becomes::Drawing
    } else if sheets::is_table(name) {
        Becomes::Table
    } else {
        return Ok(Becomes::Source);
    };
    if errand.particles.is_some() {
        return Err(refused(reasons::MEDIA_NOT_A_PICTURE).in_field("paths"));
    }
    Ok(what)
}

/// Чем кончилась сборка пакета.
#[derive(Default)]
struct Laid {
    media: Option<MediaId>,
    is_new: bool,
    /// Клип, которому досталась картинка.
    shown_by: Option<ClipId>,
}

/// Та ли запись голоса лежит под этим именем, о которой просили. О прочих файлах ничего не обещали.
fn is_seen(real: &RealPath, seen: Option<&RecordingSign>) -> Result<(), Refusal> {
    let Some(seen) = seen else { return Ok(()) };
    match is_recording(real.as_path(), seen) {
        Ok(true) => Ok(()),
        Ok(false) => Err(another_is_there()),
        Err(error) => {
            eprintln!("Записи голоса не сверить: {error}");
            Err(input::engine_failed(&error))
        }
    }
}

/// Читает файл и составляет правку: новый источник, а частицам — сразу и картинка из него.
fn source_from(
    real: &RealPath,
    errand: &ImportErrand,
    underway: &Underway<'_>,
) -> Result<Made, Refusal> {
    let (sent, particles) = (errand.file.0.clone(), errand.particles.clone());
    is_seen(real, errand.seen.as_ref())?;
    let (path, Examined { report, look }) = examined(real, underway)?;
    // Ещё раз, когда взгляд на файл уже есть: теперь до самого конца следит он, и подложить другую запись незаметно негде.
    is_seen(real, errand.seen.as_ref())?;
    let spec = report.into_source(&path);
    let place = particles.as_ref();
    let place = place.map_or(SequenceId::Root, |wish| wish.sequence);
    // Пакет собирают не один раз, и рассказывают о том, что вышло в последний.
    let laid = Arc::new(Mutex::new(Laid::default()));
    let last = Arc::clone(&laid);
    let told = move |_: &Project| {
        let laid = laid.lock().unwrap_or_else(PoisonError::into_inner);
        let media = laid.media.map(|media| media.name());
        let mut told = Map::from_iter([
            (MEDIA.to_owned(), json!(media)),
            (CHANGED.to_owned(), json!(laid.is_new)),
        ]);
        let shown_by = laid.shown_by.map(|clip| json!(clip.name()));
        told.extend(shown_by.map(|clip| (FOR.to_owned(), clip)));
        told
    };
    Ok(Made::edit(Edit {
        place: Place::of(place),
        // Файл прочитался сам по себе: жесту он не мешает, и `Escape` его не унесёт.
        while_in_hand: WhileInHand::GoesBeside,
        completes: None,
        told: Box::new(told),
        // Прочитали один файл, а в проекте оказался бы другой с тем же именем.
        last_look: Box::new(move || {
            let is_same = look.is_same();
            is_same
                .then_some(())
                .ok_or_else(|| refused(reasons::MEDIA_FILE_CHANGED))
        }),
        commands: Box::new(move |batch| {
            let mut sources = batch.document()?.media_sources().iter();
            // Раньше источник могли взять и по ссылке: под тем именем, каким файл называют сейчас.
            let names = [path.as_str(), sent.as_str()];
            let known =
                sources.find(|own| own.asset_path().is_some_and(|own| names.contains(&own)));
            let known = known.map(|own| own.id());
            let (media, is_new) = match known {
                Some(media) => (media, false),
                None => {
                    let spec = spec.clone();
                    match *batch.take(EditorCommand::AddMediaSource { spec })? {
                        DocumentChange::MediaSourceAdded { media } => (media, true),
                        // Документ ответил не о том, о чём его просили: молча готовым это не зовут.
                        _ => return Err(refused(reasons::MEDIA_FILE_UNREADABLE).into()),
                    }
                }
            };
            let mut shown_by = None;
            if let Some(wish) = &particles
                && wish.is_in_force(batch.document()?)
            {
                let (clip, edit) = (wish.clip, ParticlesEdit::Media(media));
                batch.take(EditorCommand::EditParticles { clip, edit })?;
                wish.gives(ParticlePicture::Media(media));
                shown_by = Some(clip);
            }
            *last.lock().unwrap_or_else(PoisonError::into_inner) = Laid {
                media: Some(media),
                is_new,
                shown_by,
            };
            Ok(())
        }),
    }))
}
