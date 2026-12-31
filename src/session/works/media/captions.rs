//! `captions.export`: пишет субтитры файлом SRT.
//!
//! В файл уходит то, что видит зритель: и расслышанное, и набранное руками. Место бывает свободным или занятым файлом, на замену которого согласились; любого другого
//! файла под этим именем не трогают.
use crate::{
    captions::SrtFile,
    model::{
        knowledge::Knowledge,
        project::{Place, PlaceGone, Project},
    },
    session::works::{
        craft::{About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife},
        drafts::{self, Draft, FileSeen, not_written},
        underway::Underway,
    },
};
use kernel::reasons;
use protocol::{ActsOn, HistoryEffect, Refusal, RefusalCode, Right, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::path::Path;

pub const EXPORT_CAPTIONS: &str = "captions.export";
/// Под каким именем в ответе лежит, сколько субтитров записано.
const CAPTIONS: &str = "captions";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CaptionsInput {
    /// Полный путь к файлу вместе с расширением: обычно это .srt.
    path: String,
    /// Согласие заменить файл, который там лежит: поле `lies` из отказа `works.place_taken`. Не названо — место обязано быть свободным.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replaces: Option<FileSeen>,
    /// Чьи субтитры. Не названо — главного монтажа той ветки, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<protocol::Place>,
}

impl CaptionsInput {
    /// Та же просьба от своего кода.
    pub fn of(
        path: String,
        replaces: Option<FileSeen>,
        (variant, place): (VariantId, Place),
    ) -> Self {
        Self {
            path,
            replaces,
            place: Some(operations::place_name(place, variant)),
        }
    }
}

pub struct CaptionsErrand {
    path: String,
    replaces: Option<FileSeen>,
    place: Place,
    file: SrtFile,
}

pub(super) struct ExportCaptions;

impl Craft for ExportCaptions {
    type Input = CaptionsInput;
    type Errand = CaptionsErrand;

    fn described(&self) -> Described {
        Described {
            id: EXPORT_CAPTIONS,
            summary: "Пишет субтитры файлом SRT, какими их видит зритель. Чужого файла не заменяет: место занято — отказ works.place_taken называет вид \
                      того, что там лежит, и с этим видом в replaces просьба становится согласием на замену.",
            doing: "Saving subtitles",
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::ReadContent, Right::WriteFiles],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::None,
            answer: Map::new(),
            refusals: &[
                operations::reasons::SEQUENCE_GONE,
                reasons::CAPTIONS_NONE,
                reasons::EXPORT_NO_FOLDER,
                reasons::PLACE_TAKEN,
                reasons::RESULT_NOT_STORED,
            ],
        }
    }

    fn variant_of(&self, input: &CaptionsInput) -> Option<VariantId> {
        input.place.as_ref().map(|place| place.variant)
    }

    fn order(
        &self,
        input: CaptionsInput,
        asking: &Asking<'_>,
    ) -> Result<Ordered<CaptionsErrand>, Refusal> {
        let frozen = asking.frozen()?;
        let place = input.place.as_ref().map(operations::place_of).transpose();
        let place = place.map_err(|fault| Refusal::from(fault).in_field("place"))?;
        let place = place.unwrap_or(Place::MAIN);
        let file = subtitles_in(&frozen.document, place, &frozen.knowledge);
        let file = file.map_err(|gone| Refusal::from(operations::fault_of_place(gone)))?;
        if file.is_empty() {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            return Err(refusal.because(reasons::CAPTIONS_NONE));
        }
        let errand = CaptionsErrand {
            path: input.path,
            replaces: input.replaces,
            place,
            file,
        };
        Ok(Ordered::about(frozen, errand))
    }

    /// Сами слова и их время. Как субтитры выглядят, файл не знает.
    fn inputs(&self, errand: &CaptionsErrand, document: &Project, known: &Knowledge) -> Inputs {
        let file = subtitles_in(document, errand.place, known);
        // Монтажа больше нет — нет и входа: такая перемена тоже видна.
        Inputs::of(file.ok().map(|file| (CAPTIONS.to_owned(), file.print())))
    }

    fn make(&self, errand: &CaptionsErrand, underway: &Underway<'_>) -> Result<Made, Refusal> {
        let real = underway.enter(Right::WriteFiles, &errand.path)?;
        let place = real.as_path().to_owned();
        if !SrtFile::has_folder(&place) {
            let refusal = Refusal::new(RefusalCode::NotFound);
            return Err(refusal.because(reasons::EXPORT_NO_FOLDER));
        }
        let write = |draft: &Path| {
            let written = errand.file.write(draft);
            written.map_err(|error| not_written(draft, &error))
        };
        let told = Map::from_iter([(CAPTIONS.to_owned(), json!(errand.file.count()))]);
        if let Some(agreed) = &errand.replaces {
            let draft = underway.draft_over(place, agreed.clone())?;
            write(draft.path())?;
            return Ok(Made::replacing(told, draft.seal()?));
        }
        // Тот же заказ после падения узнает свой файл по содержимому: двух разных под одним именем не бывает.
        let made_for = format!("{EXPORT_CAPTIONS}:{:x}", errand.file.print());
        let draft = underway.draft(drafts::Place::Exactly(place), &made_for)?;
        write(draft.path())?;
        let ready: Box<dyn Draft> = Box::new(draft.seal()?);
        Ok(Made::told(told).with_files([ready]))
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        super::fake::trial_of_captions()
    }
}

/// Субтитры, какими их видно из этого места.
fn subtitles_in(
    document: &Project,
    place: Place,
    knowledge: &Knowledge,
) -> Result<SrtFile, PlaceGone> {
    let seen = document.seen_from(place, knowledge)?;
    Ok(SrtFile::of(seen.visible_subtitles()))
}
