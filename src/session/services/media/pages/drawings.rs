//! Рисунки SVG: каждый становится графикой, и графика идёт за своим файлом.
use super::{OwnFile, Page, Refresh, Words};
use crate::{
    drawings::{ReadDrawing, skipped_name},
    editor::{CompoundEdit, DocumentChange, EditorCommand},
    model::{ids::CompoundId, project::Project},
    session::works::tools::{Chosen, Tools},
};
use kernel::reasons;
use operations::wire::{Wire as _, ids::Ref};
use protocol::{Refusal, RefusalCode, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use std::path::{Path, PathBuf};

pub const IMPORT: &str = "drawing.import";
pub const REFRESH: &str = "drawing.refresh";
/// Под какими именами в ответе лежит то, чего в графику взять не вышло.
pub const SKIPPED: &str = "skipped";
pub const REPLACED_FONTS: &str = "replaced_fonts";
/// И чем обновилась прежняя.
pub const UPDATE: &str = "update";
pub const GRAPHIC: &str = "graphic";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DrawingRefreshInput {
    /// Графика из файла.
    graphic: Ref<CompoundId>,
    /// Полный путь к файлу .svg или .svgz, из которого графика берётся теперь: места на монтаже и правки руками остаются. Не назван — перечитывают прежний.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

impl DrawingRefreshInput {
    /// Просьба своего кода: брать теперь из этого файла.
    pub fn from_file(graphic: CompoundId, path: String, variant: VariantId) -> Self {
        Self {
            graphic: Ref::write(&graphic),
            path: Some(path),
            variant: Some(variant),
        }
    }
}

impl From<DrawingRefreshInput> for Refresh<CompoundId> {
    fn from(input: DrawingRefreshInput) -> Self {
        Self {
            thing: input.graphic,
            path: input.path,
        }
    }
}

pub(in crate::session::services::media) struct Drawings;

impl Page for Drawings {
    type Id = CompoundId;
    type Content = ReadDrawing;
    type RefreshInput = DrawingRefreshInput;

    const IMPORT: Words = Words {
        id: IMPORT,
        summary: "Ввозит рисунки SVG: каждый становится графикой в библиотеке, а детали файла — фигурами с ручками. На файл — своя работа и свой шаг отмены. Итог \
                  каждой — графика и то, чего взять не вышло: виды пропущенного и шрифты, которых здесь нет.",
        doing: "Reading a drawing",
    };
    const REFRESH: Words = Words {
        id: REFRESH,
        summary: "Перечитывает файл графики и меняет её, если в нём стало другое, или берёт её из другого файла. За файлами, за которыми графика идёт, редактор \
                  смотрит сам.",
        doing: "Updating a graphic",
    };
    const PROBLEMS: Words = Words {
        id: "drawing.problems",
        summary: "Графики, чей файл сейчас не читается, и почему. Сами графики при этом целы и остаются прежними.",
        doing: "",
    };
    const THING: &'static str = GRAPHIC;
    const REFUSALS: &'static [&'static str] = &[
        operations::reasons::COMPOUND_NOT_FOUND,
        reasons::DRAWING_UNREADABLE,
        reasons::MEDIA_NO_FILE,
        reasons::MEDIA_FILE_MISSING,
        reasons::MEDIA_FILE_CLOSED,
        reasons::MEDIA_NOT_A_FILE,
        reasons::MEDIA_FILE_TOO_LARGE,
        reasons::MEDIA_FILE_CHANGED,
        reasons::MEDIA_FILE_UNREADABLE,
    ];

    fn variant_of(input: &DrawingRefreshInput) -> Option<VariantId> {
        input.variant
    }

    fn check_name(_: &Path) -> Result<(), Refusal> {
        // Рисунок узнают по содержимому: расширение у него бывает и чужое.
        Ok(())
    }

    fn read(path: &Path, content: &[u8], tools: &Tools) -> Result<ReadDrawing, Refusal> {
        ReadDrawing::read(path, content, &tools.media.fonts).map_err(|error| {
            let refusal = Refusal::new(RefusalCode::Failed);
            refusal
                .because(reasons::DRAWING_UNREADABLE)
                .with("why", error.to_string())
        })
    }

    fn filed(document: &Project) -> Vec<(CompoundId, OwnFile)> {
        let drawings = document.drawings();
        let filed = drawings.map(|(compound, file)| {
            let own = OwnFile {
                path: PathBuf::from(&file.path),
                is_followed: file.is_followed,
            };
            (compound.id(), own)
        });
        filed.collect()
    }

    fn new_thing(read: &ReadDrawing, chosen: &Chosen, document: &Project) -> EditorCommand {
        let own = chosen.media.new_drawing;
        let mut drawing = read.fitted(document.settings().frame_size(), own.share);
        drawing.file.is_followed = own.follows_file;
        EditorCommand::Compound(CompoundEdit::AddDrawing {
            drawing: Box::new(drawing),
            length: own.length,
        })
    }

    fn from_now_on(
        read: &ReadDrawing,
        compound: CompoundId,
        document: &Project,
    ) -> Option<EditorCommand> {
        let before = document.compound(compound)?.file()?;
        Some(EditorCommand::Compound(CompoundEdit::UpdateDrawing {
            compound,
            drawing: Box::new(read.instead_of(before)),
        }))
    }

    fn renewed(
        read: &ReadDrawing,
        compound: CompoundId,
        document: &Project,
    ) -> Option<EditorCommand> {
        let before = document.compound(compound)?.file()?;
        if before.print == read.print() {
            return None;
        }
        Self::from_now_on(read, compound, document)
    }

    fn added(change: &DocumentChange) -> Option<CompoundId> {
        match change {
            DocumentChange::DrawingAdded { compound } => Some(*compound),
            _ => None,
        }
    }

    fn told(read: &ReadDrawing, change: Option<&DocumentChange>) -> Map<String, Value> {
        let skipped = read.skipped().into_iter().map(skipped_name);
        let mut told = Map::from_iter([
            (SKIPPED.to_owned(), skipped.collect()),
            (REPLACED_FONTS.to_owned(), json!(read.replaced_fonts())),
        ]);
        if let Some(DocumentChange::DrawingUpdated { update, .. }) = change {
            let update = json!({
                "added": update.added,
                "removed": update.removed,
                "orphans": update.orphans,
            });
            told.insert(UPDATE.to_owned(), update);
        }
        told
    }

    #[cfg(test)]
    fn trial_of_import() -> crate::session::works::proof::Trial {
        super::super::fake::trial_of_drawing_import()
    }

    #[cfg(test)]
    fn trial_of_refresh() -> crate::session::works::proof::Trial {
        super::super::fake::trial_of_drawing_refresh()
    }
}
