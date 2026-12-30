//! `media.source.relink`: ставит на место потерянного файла другой.
//!
//! Файл сначала читают и только потом меняют путь: неподходящую замену называют, а проект остаётся прежним. Команда языка `media.relink`
//! меняет путь не глядя.
use super::{
    craft::{Asking, Craft, Described, Edit, Inputs, Made, Occupation, Ordered},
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
    Access,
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

/// Источник, которому нашли файл, из итога работы.
pub fn relinked(told: &Value) -> Option<MediaId> {
    MediaId::of_name(&told.get(SOURCE)?.as_str()?.parse().ok()?)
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
    path: MediaPath,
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
            occupation: Occupation::Files,
            rights: &[Right::EditDirectly],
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
            ],
        }
    }

    fn variant_of(&self, input: &RelinkInput) -> Option<VariantId> {
        input.variant
    }

    fn access(&self, input: &RelinkInput) -> Result<Vec<Access>, Refusal> {
        Ok(vec![Access {
            right: Right::ReadFiles,
            path: Some(input.path.clone()),
        }])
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
        let real = asking.asked.real(&input.path).map(RealPath::as_path);
        let real = real.ok_or_else(|| Refusal::new(RefusalCode::Forbidden).in_field("path"))?;
        // Путь, который не записать текстом, в документ не положить.
        let path = real.to_str().and_then(|path| MediaPath::new(path).ok());
        let path = path.ok_or_else(|| refused(MEDIA_PATH_EMPTY).in_field("path"))?;
        Ok(Ordered::about(frozen, RelinkErrand { media, path }))
    }

    /// Источник убрали или ему уже нашли другой файл — эта замена опоздала.
    fn inputs(&self, errand: &RelinkErrand, document: &Project, _: &Knowledge) -> Inputs {
        let source = document.media_source(errand.media);
        let source = source.map(|own| (own.id().value(), own.content_key().revision().value()));
        let source = source.map(|(id, revision)| (format!("media:{id}"), revision));
        Inputs::of(source)
    }

    fn make(&self, errand: &RelinkErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let RelinkErrand { media, path } = errand;
        let (media, path) = (*media, path.clone());
        let report = (underway.tools().examine)(&path, underway.stop_flag());
        let report = report.map_err(|error| unreadable(&error))?;
        let file = media.name();
        Ok(Made::Edit(Edit {
            place: Place::MAIN,
            // Файл нашёлся сам по себе: жесту он не мешает, и `Escape` его не унесёт.
            while_in_hand: WhileInHand::GoesBeside,
            told: Map::from_iter([(SOURCE.to_owned(), json!(file))]),
            commands: Box::new(move |batch| {
                let document = batch.document()?;
                let source = document.media_source(media);
                let source = source.ok_or_else(|| refused(MEDIA_NOT_FOUND))?;
                // Клипов за это время могло прибавиться: хватать должно нынешним.
                check(document, source, &report)?;
                let path = path.as_str().to_owned();
                batch.take(EditorCommand::RelinkMediaSource { media, path })?;
                Ok(())
            }),
        }))
    }
}

fn refused(reason: &str) -> Refusal {
    Refusal::new(RefusalCode::NotAllowedHere).because(reason)
}

/// Слова FFmpeg с путями остаются владельцу, а заказчику — вид беды.
fn unreadable(error: &EngineError) -> Refusal {
    eprintln!("Файл для замены не прочитан: {error}");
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
