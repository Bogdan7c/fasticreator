//! Таблицы CSV: одна таблица на файл, и таблица идёт за своим файлом.
use super::{OwnFile, Page, Refresh, Words};
use crate::{
    editor::{DocumentChange, EditorCommand},
    model::{
        ids::TableId,
        project::{Project, TableEdit},
        table::{TableFile, TableSpec},
    },
    session::works::tools::{Chosen, Tools},
};
use kernel::reasons;
use operations::wire::{Wire as _, ids::Ref};
use protocol::{Refusal, RefusalCode, Value, VariantId};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, json};
use sheets::ReadSheet;
use std::path::{Path, PathBuf};

pub const IMPORT: &str = "table.import";
pub const REFRESH: &str = "table.refresh";
pub const TABLE: &str = "table";
/// Под каким именем в ответе лежит, сколько строк прочитано.
pub const ROWS: &str = "rows";
/// И что в файле показалось странным: виды и номера строк.
pub const ODDITIES: &str = "oddities";

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TableRefreshInput {
    /// Таблица из файла.
    table: Ref<TableId>,
    /// Полный путь к файлу .csv или .tsv, из которого таблица берётся теперь и за которым идёт. Не назван — перечитывают прежний.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
    /// Ветка. Не названа — та, которую вы показываете.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    variant: Option<VariantId>,
}

impl TableRefreshInput {
    /// Просьба своего кода: брать теперь из этого файла.
    pub fn from_file(table: TableId, path: String, variant: VariantId) -> Self {
        Self {
            table: Ref::write(&table),
            path: Some(path),
            variant: Some(variant),
        }
    }
}

impl From<TableRefreshInput> for Refresh<TableId> {
    fn from(input: TableRefreshInput) -> Self {
        Self {
            thing: input.table,
            path: input.path,
        }
    }
}

/// Прочитанная таблица и её файл.
pub struct TakenTable {
    path: PathBuf,
    read: ReadSheet,
}

impl TakenTable {
    fn file(&self, is_followed: bool) -> TableFile {
        TableFile {
            path: self.path.to_string_lossy().into_owned(),
            is_followed,
        }
    }
}

pub(in crate::session::services::media) struct Tables;

impl Page for Tables {
    type Id = TableId;
    type Content = TakenTable;
    type RefreshInput = TableRefreshInput;

    const IMPORT: Words = Words {
        id: IMPORT,
        summary: "Ввозит таблицы CSV и TSV. На файл — своя работа и свой шаг отмены. Итог каждой — таблица, сколько в ней строк и что показалось странным: \
                  сдвинутые строки, ошибки вместо значений, обрезанный конец. Книги Excel, OpenDocument и Numbers не читаются: их сохраняют как CSV.",
        doing: "Reading a table",
    };
    const REFRESH: Words = Words {
        id: REFRESH,
        summary: "Перечитывает файл таблицы и меняет её, если в нём стало другое, или берёт её из другого файла. За файлами, за которыми таблица идёт, редактор \
                  смотрит сам.",
        doing: "Updating a table",
    };
    const PROBLEMS: Words = Words {
        id: "table.problems",
        summary: "Таблицы, чей файл сейчас не читается, и почему. Сами таблицы при этом целы и остаются прежними.",
        doing: "",
    };
    const THING: &'static str = TABLE;
    const REFUSALS: &'static [&'static str] = &[
        operations::reasons::TABLE_NOT_FOUND,
        reasons::TABLE_IS_WORKBOOK,
        reasons::TABLE_UNREADABLE,
        reasons::MEDIA_NO_FILE,
        reasons::MEDIA_FILE_MISSING,
        reasons::MEDIA_FILE_CLOSED,
        reasons::MEDIA_NOT_A_FILE,
        reasons::MEDIA_FILE_TOO_LARGE,
        reasons::MEDIA_FILE_CHANGED,
        reasons::MEDIA_FILE_UNREADABLE,
    ];

    fn variant_of(input: &TableRefreshInput) -> Option<VariantId> {
        input.variant
    }

    fn check_name(path: &Path) -> Result<(), Refusal> {
        if sheets::is_workbook(path) {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            return Err(refusal.because(reasons::TABLE_IS_WORKBOOK));
        }
        Ok(())
    }

    fn read(path: &Path, content: &[u8], _: &Tools) -> Result<TakenTable, Refusal> {
        let read = sheets::read_file(content).map_err(|error| {
            let refusal = Refusal::new(RefusalCode::Failed);
            refusal
                .because(reasons::TABLE_UNREADABLE)
                .with("why", error.to_string())
        })?;
        Ok(TakenTable {
            path: path.to_owned(),
            read,
        })
    }

    fn filed(document: &Project) -> Vec<(TableId, OwnFile)> {
        let tables = document.tables().iter();
        let filed = tables.filter_map(|table| {
            let file = table.file()?;
            let own = OwnFile {
                path: PathBuf::from(&file.path),
                is_followed: file.is_followed,
            };
            Some((table.id(), own))
        });
        filed.collect()
    }

    fn new_thing(taken: &TakenTable, chosen: &Chosen, _: &Project) -> EditorCommand {
        let name = taken.path.file_name().unwrap_or(taken.path.as_os_str());
        EditorCommand::EditTable(TableEdit::Add(TableSpec {
            name: name.to_string_lossy().into_owned(),
            sheet: taken.read.sheet.clone(),
            file: Some(taken.file(chosen.media.tables_follow_files)),
            mark: None,
        }))
    }

    fn from_now_on(
        taken: &TakenTable,
        table: TableId,
        document: &Project,
    ) -> Option<EditorCommand> {
        document.tables().get(table)?;
        let edits = [
            TableEdit::Refill {
                table,
                sheet: taken.read.sheet.clone(),
            },
            TableEdit::SetFile {
                table,
                file: Some(taken.file(true)),
            },
        ];
        let edits = edits.map(EditorCommand::EditTable);
        Some(EditorCommand::Group(edits.into()))
    }

    fn renewed(taken: &TakenTable, table: TableId, document: &Project) -> Option<EditorCommand> {
        let sheet = &taken.read.sheet;
        let before = document.tables().get(table)?;
        let is_other = before.sheet() != sheet;
        is_other.then(|| {
            let sheet = sheet.clone();
            EditorCommand::EditTable(TableEdit::Refill { table, sheet })
        })
    }

    fn added(change: &DocumentChange) -> Option<TableId> {
        match change {
            DocumentChange::TableAdded { table } => Some(*table),
            _ => None,
        }
    }

    fn told(taken: &TakenTable, _: Option<&DocumentChange>) -> Map<String, Value> {
        let read = &taken.read;
        Map::from_iter([
            (ROWS.to_owned(), json!(read.sheet.rows().len())),
            (ODDITIES.to_owned(), json!(read.oddities)),
        ])
    }

    #[cfg(test)]
    fn trial_of_import() -> crate::session::works::proof::Trial {
        super::super::fake::trial_of_table_import()
    }

    #[cfg(test)]
    fn trial_of_refresh() -> crate::session::works::proof::Trial {
        super::super::fake::trial_of_table_refresh()
    }
}
