//! Ввоз: на каждый файл — своя работа и своя правка. Один не прочитался — остальные лягут всё равно.
use super::{Page, edit, taken_from};
use crate::{
    model::{knowledge::Knowledge, project::Project},
    session::services::media::files_input::{FilesInput, NamedFile},
    session::works::{
        craft::{
            About, Asking, Craft, Described, Inputs, Made, Occupation, Ordered, SignsOfLife, Yields,
        },
        tools::Memory,
        underway::Underway,
    },
};
use protocol::{ActsOn, HistoryEffect, Refusal, Right, VariantId};
use serde_json::Map;
use std::{marker::PhantomData, sync::Arc};

/// `drawing.import`, `table.import`.
pub(in crate::session::services::media) struct Importing<Kind>(PhantomData<Kind>);

impl<Kind> Importing<Kind> {
    pub const fn new() -> Self {
        Self(PhantomData)
    }
}

impl<Kind: Page> Craft for Importing<Kind> {
    type Input = FilesInput;
    type Errand = NamedFile;

    fn described(&self) -> Described {
        Described {
            id: Kind::IMPORT.id,
            summary: Kind::IMPORT.summary,
            doing: Kind::IMPORT.doing,
            occupation: Occupation::Files,
            signs: SignsOfLife::Given,
            about: About::Project,
            rights: &[Right::EditDirectly, Right::ReadFiles],
            acts_on: ActsOn::OneVariant,
            history: HistoryEffect::OneStep,
            answer: Map::new(),
            refusals: Kind::REFUSALS,
        }
    }

    fn variant_of(&self, input: &FilesInput) -> Option<VariantId> {
        input.variant()
    }

    fn yields(&self) -> Yields<FilesInput> {
        Yields::Many(FilesInput::one_by_one)
    }

    fn order(&self, input: FilesInput, asking: &Asking<'_>) -> Result<Ordered<NamedFile>, Refusal> {
        Ok(Ordered::about(asking.frozen()?, input.sole()?))
    }

    /// Сама она ни за что не берётся.
    fn will_not_retry(&self, _: &str, _: &Memory, _: &Refusal) {}

    fn inputs(&self, _: &NamedFile, _: &Project, _: &Knowledge) -> Inputs {
        Inputs::none(
            "новая вещь ни на что в документе не смотрит: место в кадре ей находят, когда она ложится",
        )
    }

    fn make(&self, file: &NamedFile, underway: &Underway<'_>) -> Result<Made, Refusal> {
        page_from::<Kind>(file, underway)
    }

    #[cfg(test)]
    fn trial(&self) -> crate::session::works::proof::Trial {
        Kind::trial_of_import()
    }
}

/// Читает файл и составляет правку: в проекте появится вещь этого вида.
pub(in crate::session::services::media) fn page_from<Kind: Page>(
    file: &NamedFile,
    underway: &Underway<'_>,
) -> Result<Made, Refusal> {
    let real = underway.enter(Right::ReadFiles, &file.0)?;
    let path = real.as_path();
    Kind::check_name(path)?;
    let content = Arc::new(taken_from::<Kind>((path, path), underway)?);
    underway.tools().media.memory.pages.is_read(path);
    let (page, chosen) = (Arc::clone(&content), underway.settings().clone());
    Ok(Made::edit(edit::<Kind>(content, None, move |document| {
        Ok(Some(Kind::new_thing(&page, &chosen, document)))
    })))
}
