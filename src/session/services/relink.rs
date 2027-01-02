//! `media.source.relink`: ставит на место потерянного файла другой.
//!
//! Файл сначала читают и только потом меняют путь: неподходящую замену называют, а проект остаётся прежним. Команда языка `media.relink`
//! меняет путь не глядя.
use crate::session::works::{
    craft::{
        About, Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered, Replaced,
        SignsOfLife,
    },
    tools::Examined,
    tools::Memory,
    underway::Underway,
};
use crate::{
    editor::EditorCommand,
    engine::ports::input,
    media::{MediaPath, SourceReport},
    model::{
        ids::MediaId,
        knowledge::Knowledge,
        media::{MediaKind, MediaSource},
        project::{Place, Project},
    },
};
use kernel::{RealPath, WhileInHand, reasons};
use media_engine::error::EngineError;
use operations::{
    reasons::{MEDIA_HAS_NO_PICTURE, MEDIA_NOT_FOUND, MEDIA_PATH_EMPTY, MEDIA_TOO_SHORT},
    wire::{
        Around, Wire,
        ids::{Numbered as _, Ref},
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};

pub const RELINK: &str = "media.source.relink";
/// Под каким именем в итоге лежит источник, которому нашли файл.
const SOURCE: &str = "media";

/// Под каким — ревизия его файла: по ней видно, стоит ли находка на месте до сих пор.
const VERSION: &str = "version";

/// Источник, которому нашли файл, из итога работы и ревизия, с которой файл встал.
pub fn relinked(told: &Value) -> Option<(MediaId, u64)> {
    let media = MediaId::of_name(&told.get(SOURCE)?.as_str()?.parse().ok()?)?;
    Some((media, told.get(VERSION)?.as_u64()?))
}

/// Ревизия файла у этого источника. Другой файл — другая.
pub fn version_of(source: &MediaSource) -> u64 {
    source.content_key().revision().value()
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RelinkInput {
    /// Источник из библиотеки.
    media: Ref<MediaId>,
    /// Полный путь к файлу, который встанет на его место.
    path: String,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

impl RelinkInput {
    /// Та же просьба от своего кода.
    pub fn of(media: MediaId, path: String, variant: VariantId) -> Self {
        Self {
            media: Ref::write(&media),
            path,
            variant: Some(variant),
        }
    }
}

pub struct RelinkErrand {
    media: MediaId,
    /// Путь, каким его прислали.
    path: String,
}

pub(super) struct Relink;

impl Craft for Relink {
    type Input = RelinkInput;
    type Errand = RelinkErrand;

    fn described(&self) -> Described {
        Described {
            id: RELINK,
            summary: "Читает файл и, если его хватает всем клипам источника, ставит на место прежнего одной правкой. Не подошёл — работа \
                      кончается причиной, а проект не меняется.",
            doing: "Checking a replacement file",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly, Right::ReadFiles],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: &[
                MEDIA_NOT_FOUND,
                MEDIA_PATH_EMPTY,
                MEDIA_HAS_NO_PICTURE,
                reasons::MEDIA_HAS_NO_SOUND,
                reasons::MEDIA_OTHER_KIND,
                MEDIA_TOO_SHORT,
                reasons::MEDIA_FILE_MISSING,
                reasons::MEDIA_FILE_UNREADABLE,
                reasons::MEDIA_FILE_CHANGED,
            ],
        }
    }

    fn variant_of(&self, input: &RelinkInput) -> Option<VariantId> {
        input.variant
    }

    fn order(
        &self,
        input: RelinkInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<RelinkErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let media = input::field(input.media, &around, "media")?;
        let path = input.path;
        if path.trim().is_empty() {
            return Err(refused(MEDIA_PATH_EMPTY).in_field("path"));
        }
        Ok(Ordered::about(frozen, RelinkErrand { media, path }))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    /// Источник убрали или ему уже нашли другой файл — эта замена опоздала.
    fn inputs(&self, errand: &RelinkErrand, document: &Project, _: &Knowledge) -> Inputs {
        Inputs::default().with_files(document.media_source(errand.media))
    }

    /// Какой файл у источника сейчас. Тем временем его нашли рукой — этот выбор позже просьбы, и повтор его не меняет.
    fn replaces(&self, errand: &RelinkErrand, document: &Project, _: &Knowledge) -> Vec<Replaced> {
        let source = document.media_source(errand.media);
        let file = source.map(|own| Replaced::of("file", &own.asset_path()));
        file.into_iter().collect()
    }

    fn make(&self, errand: &RelinkErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let media = errand.media;
        let real = underway.enter(Right::ReadFiles, &errand.path)?;
        let (path, Examined { report, look }) = examined(&real, underway)?;
        Ok(Made::edit(Edit {
            place: Place::MAIN,
            // Файл нашёлся сам по себе: жесту он не мешает, и `Escape` его не унесёт.
            while_in_hand: WhileInHand::GoesBeside,
            told: Box::new(move |document| {
                let version = document.media_source(media).map(version_of);
                Map::from_iter([
                    (SOURCE.to_owned(), json!(media.name())),
                    (VERSION.to_owned(), json!(version)),
                ])
            }),
            // Проверили один файл, а поставить могли бы другой с тем же именем.
            completes: None,
            last_look: Box::new(move || {
                let is_same = look.is_same();
                is_same
                    .then_some(())
                    .ok_or_else(|| refused(reasons::MEDIA_FILE_CHANGED))
            }),
            commands: Box::new(move |batch| {
                let document = batch.document()?;
                let source = document.media_source(media);
                let source = source.ok_or_else(|| refused(MEDIA_NOT_FOUND))?;
                // Клипов за это время могло прибавиться: хватать должно нынешним.
                check(document, source, &report)?;
                let path = path.as_str().to_owned();
                let is_other = source.asset_path() != Some(path.as_str());
                batch.take(EditorCommand::RelinkMediaSource { media, path })?;
                // Вместе с файлом своими становятся и его длина, и размер кадра: прежние говорили о потерянном. Нашёлся он там же, где и был, — сменись он, скажет `media.source.renew`.
                if is_other {
                    let found = report.content();
                    let found = found.map_err(|_| refused(reasons::MEDIA_FILE_UNREADABLE))?;
                    let found = Some(found);
                    batch.take(EditorCommand::RenewMediaSource { media, found })?;
                }
                Ok(())
            }),
        }))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        use crate::session::works::{proof, proof_kinds as kinds};
        let (film, media, _) = crate::session::works::fake::spoken_film();
        let found = crate::session::works::fake::voice()
            .to_string_lossy()
            .into_owned();
        // Прежнего места больше нет: иначе искать было бы нечего, и замена ничего бы не меняла.
        let former = film.media_source(media).and_then(|own| own.asset_path());
        let former = former.expect("у голоса есть файл").to_owned();
        let moved = [(former, "/lost/voice.wav".to_owned())].into();
        let film = document::project_file::relocated(&film, &moved).unwrap();
        let input = RelinkInput::of(media, found, VariantId::MAIN);
        // Замену мерят по длине и потокам клипов, а клипы ищут и в составных: их тут нет.
        let lacks = [
            kinds::PICTURE,
            kinds::NOTES,
            kinds::BESIDE_THE_FILM,
            kinds::SWAPPED_FILE,
            kinds::DRESSED_CLIPS,
            kinds::SPEECH,
            &[kinds::ANSWERS],
        ];
        let other = EditorCommand::RelinkMediaSource {
            media,
            path: "/found/by/hand.wav".to_owned(),
        };
        proof::Stage::of(film, json!(input), lacks).by_hand([(Place::MAIN, other)])
    }
}

fn refused(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reason)
}

/// Читает файл, на который пустили заказчика: каким он ляжет в документ и что в нём.
pub(super) fn examined(
    real: &RealPath,
    underway: &Underway<'_>,
) -> Result<(MediaPath, Examined), Refusal> {
    // Путь, который не записать текстом, в документ не положить.
    let path = real.as_path().to_str();
    let path = path.and_then(|path| MediaPath::new(path).ok());
    let path = path.ok_or_else(|| refused(MEDIA_PATH_EMPTY).in_field("path"))?;
    let examined = (underway.tools().examine)(&path, underway.steps());
    Ok((path, examined.map_err(|error| unreadable(&error))?))
}

/// Слова FFmpeg с путями остаются владельцу, а заказчику — вид беды.
fn unreadable(error: &EngineError) -> Refusal {
    eprintln!("Файл не прочитан: {error}");
    refused(match error {
        EngineError::SourceMissing(_) => reasons::MEDIA_FILE_MISSING,
        _ => reasons::MEDIA_FILE_UNREADABLE,
    })
}

/// Хватит ли файла всем клипам, которые берут этот материал.
fn check(document: &Project, source: &MediaSource, report: &SourceReport) -> Result<(), Refusal> {
    // Картинка вместо видео или наоборот.
    if source.is_still() != report.is_still() {
        return Err(refused(reasons::MEDIA_OTHER_KIND));
    }
    let clips = document.clips_everywhere();
    for clip in clips.filter(|clip| clip.media_source() == Some(source.id())) {
        match clip.stream() {
            MediaKind::Video if !report.streams().video => {
                return Err(refused(MEDIA_HAS_NO_PICTURE));
            }
            MediaKind::Audio if !report.streams().audio => {
                return Err(refused(reasons::MEDIA_HAS_NO_SOUND));
            }
            _ => {}
        }
        // Картинка годится для клипа любой длины.
        if !report.is_still() && !clip.fits_material(report.duration()) {
            return Err(refused(MEDIA_TOO_SHORT));
        }
    }
    // Клипов может и не быть, но карточка обещает потоки, которые нужны будущим клипам.
    let (had, has) = (source.streams(), report.streams());
    if had.video && !has.video {
        return Err(refused(MEDIA_HAS_NO_PICTURE));
    }
    if had.audio && !has.audio {
        return Err(refused(reasons::MEDIA_HAS_NO_SOUND));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        media::{MediaSourceSpec, MediaStreams},
        project::{ClipSpec, Speed, TrackKind},
        settings::ProjectSettings,
        time::{Time, TimeRange},
    };
    use crate::test_support::DirectEdits;

    fn seconds(value: f64) -> Time {
        Time::try_from_secs_f64(value).unwrap()
    }

    /// Десятисекундное видео, из которого монтаж берёт первые четыре секунды.
    fn project() -> (Project, MediaId) {
        let mut project = Project::new(ProjectSettings::default());
        let streams = MediaStreams::only(MediaKind::Video);
        let media = project
            .add_source(MediaSourceSpec::new("lost.mp4", streams, seconds(10.0)))
            .unwrap();
        let track = project.add_track(TrackKind::Video, "V1");
        let range = TimeRange::new(Time::ZERO, seconds(4.0)).unwrap();
        let spec = ClipSpec::media("lost.mp4", media, range, Time::ZERO, Speed::NORMAL);
        project.add_clip(track, spec).unwrap();
        (project, media)
    }

    #[test]
    fn a_replacement_must_cover_what_the_clips_use() {
        let (project, media) = project();
        let source = project.media_source(media).unwrap();
        let size = ProjectSettings::default().frame_size();
        let video = |length| SourceReport::of(MediaKind::Video, seconds(length)).with_video(size);
        let verdict = |report| {
            let checked = check(&project, source, &report);
            checked.map_err(|refusal| refusal.reason.map(String::from).unwrap_or_default())
        };
        assert_eq!(verdict(video(4.0)), Ok(()));
        assert_eq!(verdict(video(3.0)), Err(MEDIA_TOO_SHORT.to_owned()));
        assert_eq!(
            verdict(SourceReport::of(MediaKind::Audio, seconds(10.0)).with_audio()),
            Err(MEDIA_HAS_NO_PICTURE.to_owned())
        );
        let still = video(4.0).into_still_image();
        assert_eq!(verdict(still), Err(reasons::MEDIA_OTHER_KIND.to_owned()));
    }
}
