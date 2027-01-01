//! Чтение `graphic.rows`: что выйдет из каждой строки таблицы, если наполнить ею графику, и чего строке не хватает.
//!
//! Проверяет строки тот же код, что и в окне. На диск за картинками ходит поток того, кто спросил, и только за файлами, которые ему открыты.
use super::{
    findings::seen,
    input,
    measures::{described, told},
};
use crate::model::{
    ids::{ClipId, TableId},
    per_row::{Field, RowCheck, RowFill, Trouble, Whereabouts, matched_columns},
    table::Table,
};
use kernel::{Host, Reading, ReadingAsked, Readings, WeakHost};
use operations::{
    Access, reasons,
    wire::{
        Around, Wire as _,
        graphics::OutsideValues,
        ids::{ClipRef, Key, TableRef},
    },
};
use protocol::{Capability, ClientId, Refusal, RefusalCode, Right};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::OnceLock,
};

const ROWS: &str = "graphic.rows";

/// Сколько строк на странице, если не сказано: проверить строку — это набрать её слова заново.
const USUAL_PAGE: usize = 100;

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RowsInput {
    table: TableRef,
    /// Графика, которую наполняют.
    clip: ClipRef,
    /// Из какой колонки взять ручку: имя ручки и имя колонки, `null` — ручку не трогать. Неназванным колонку подбирают по имени.
    #[serde(default)]
    #[schemars(with = "BTreeMap<String, Option<String>>")]
    columns: BTreeMap<Key, Option<String>>,
    /// Где лежит картинка, которую рядом с таблицей не нашли: что написано в ячейке и полный путь к файлу.
    #[serde(default)]
    pictures: BTreeMap<String, String>,
}

#[derive(Serialize, JsonSchema)]
struct RowsTold {
    /// Ручки графики, которые может наполнить таблица.
    knobs: Vec<KnobTold>,
    rows: Vec<RowTold>,
}

#[derive(Serialize, JsonSchema)]
struct KnobTold {
    knob: String,
    /// Как её зовёт человек: этим же именем её называют беды строк.
    name: String,
    /// Колонка, из которой её берут. Пусто — ручка остаётся, как есть.
    column: Option<String>,
}

#[derive(Serialize, JsonSchema)]
struct RowTold {
    /// Номер с нуля.
    row: usize,
    /// Можно ли сделать из неё клип или видео.
    is_ready: bool,
    /// Что подставят: эти же значения берут `graphic.place_rows` и поле `row` у `export.video`.
    values: OutsideValues,
    troubles: Vec<TroubleTold>,
}

/// Что не так со строкой. Ужатые и вылезшие слова и пустая ячейка — повод взглянуть, остальное строку не пускает.
#[derive(Serialize, JsonSchema)]
#[serde(tag = "trouble", rename_all = "snake_case")]
enum TroubleTold {
    /// Буквы ужмутся до стольких процентов.
    Shrinks { knob: String, percent: u32 },
    /// Слова вылезут за край кадра.
    BeyondFrame { knob: String },
    /// Ячейка пуста.
    Empty { knob: String },
    /// Такой картинки нет ни рядом с таблицей, ни в проекте.
    PictureMissing { picture: String },
    /// Картинка на диске есть, но в проект её ещё не добавили: это делает `media.import`.
    PictureOutside { file: String },
    /// Есть ли картинка на диске, этой программе не скажут: права `read_files` на это место у неё нет.
    PictureUnseen { picture: String },
    /// Число можно понять двояко: что значит запятая, говорит `table.set_decimal_mark`.
    TwoWays { knob: String, cell: String },
    /// В ячейке ошибка электронной таблицы.
    SpreadsheetError { knob: String, cell: String },
    /// В ячейке не то, чего ждёт ручка.
    Unreadable { knob: String, cell: String },
}

impl From<Trouble> for TroubleTold {
    fn from(trouble: Trouble) -> Self {
        match trouble {
            Trouble::Shrinks { knob, percent } => Self::Shrinks { knob, percent },
            Trouble::BeyondFrame { knob } => Self::BeyondFrame { knob },
            Trouble::Empty { knob } => Self::Empty { knob },
            Trouble::PictureMissing { file } => Self::PictureMissing { picture: file },
            Trouble::PictureOutside { file } => Self::PictureOutside {
                file: file.display().to_string(),
            },
            Trouble::PictureUnseen { file } => Self::PictureUnseen { picture: file },
            Trouble::TwoWays { knob, cell } => Self::TwoWays { knob, cell },
            Trouble::SpreadsheetError { knob, cell } => Self::SpreadsheetError { knob, cell },
            Trouble::Unreadable { knob, cell } => Self::Unreadable { knob, cell },
        }
    }
}

fn row_told(row: usize, fill: RowFill) -> RowTold {
    RowTold {
        row,
        is_ready: fill.is_ready(),
        values: OutsideValues::write(&fill.values),
        troubles: fill.troubles.into_iter().map(TroubleTold::from).collect(),
    }
}

/// Порт этого чтения.
#[derive(Default)]
pub struct Rows {
    /// Ядро, которому он отвечает: оно знает, какие файлы кому открыты.
    host: OnceLock<WeakHost>,
}

impl Rows {
    pub fn serve(&self, host: &Host) {
        // Ядро у программы одно, и второго раза не бывает.
        let _ = self.host.set(host.weak());
    }

    /// Лежит ли файл на месте. О закрытом для программы не говорят ничего.
    fn look(&self, client: ClientId, file: &Path) -> Whereabouts {
        let host = self.host.get().and_then(WeakHost::upgrade);
        let access = file.to_str().map(|path| Access {
            right: Right::ReadFiles,
            path: Some(path.to_owned()),
        });
        let may_look = host.zip(access);
        if !may_look.is_some_and(|(host, access)| host.lets(client, access)) {
            return Whereabouts::Unknown;
        }
        // Не открылся путь — картинки там для нас нет, по какой бы причине это ни было.
        let real = file.canonicalize().ok().filter(|real| real.is_file());
        real.map_or(Whereabouts::Nowhere, Whereabouts::At)
    }

    fn rows(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        let wanted: RowsInput = input::read(asked.input)?;
        let frozen = &asked.frozen;
        let names = input::no_names();
        let around = Around::new(&frozen.document, &names, &frozen.knowledge);
        let table: TableId = input::field(wanted.table, &around, "table")?;
        let clip: ClipId = input::field(wanted.clip, &around, "clip")?;
        let mut chosen = BTreeMap::new();
        for (knob, column) in wanted.columns {
            chosen.insert(input::field(knob, &around, "columns")?, column);
        }
        let located = wanted.pictures.into_iter();
        let located = located.map(|(cell, file)| (cell, PathBuf::from(file)));
        let located: BTreeMap<String, PathBuf> = located.collect();

        let document = seen(frozen)?;
        let table = document.tables().get(table);
        let table = table.ok_or_else(|| Refusal::new(RefusalCode::NotFound).in_field("table"))?;
        let shown = document.clip(clip);
        let shown = shown.ok_or_else(|| Refusal::new(RefusalCode::NotFound).in_field("clip"))?;
        let inside = shown.compound().and_then(|own| document.compound(own));
        // Диаграмма и так показывает всю таблицу: копия на строку ей ни к чему.
        let inside = inside.filter(|inside| inside.chart().is_none());
        let outside = inside.and_then(|_| shown.outside());
        let outside = outside.ok_or_else(not_a_graphic)?;
        let fields = matched_columns(outside.face(), table, &chosen);

        let first = input::after(asked.page)?.unwrap_or_default() as usize;
        let most = asked.page.map_or(USUAL_PAGE, |page| page.most as usize);
        let total = table.sheet().rows().len();
        let last = first.saturating_add(most.max(1)).min(total);
        let look = |file: &Path| self.look(asked.client, file);
        let check = RowCheck {
            document: &document,
            knowledge: &frozen.knowledge,
            table,
            clip,
            fields: &fields,
            located: &located,
            look: &look,
        };
        let rows = (first..last).map(|row| row_told(row, check.row(row)));
        let answer = RowsTold {
            rows: rows.collect(),
            knobs: fields.iter().map(|field| knob_told(field, table)).collect(),
        };
        Ok(Reading {
            items: told(&answer)?,
            next: (last < total).then(|| last.to_string()),
        })
    }
}

fn knob_told(field: &Field, table: &Table) -> KnobTold {
    let names = table.sheet().columns();
    KnobTold {
        knob: field.knob.id.as_str().to_owned(),
        name: field.knob.name.clone(),
        column: field.column.and_then(|column| names.get(column).cloned()),
    }
}

fn not_a_graphic() -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
    refusal.because(reasons::CLIP_NOT_COMPOUND).in_field("clip")
}

impl Readings for Rows {
    fn list(&self) -> Vec<Capability> {
        vec![described::<RowsInput, RowsTold>(
            ROWS,
            "Что выйдет из каждой строки таблицы, если наполнить ею графику: значения ручек и чего строке не хватает. Проект не меняется. Лежит ли картинка на диске, говорят только о \
             файлах, которые программе открыты правом read_files.",
            Right::ReadContent,
            &[reasons::CLIP_NOT_COMPOUND],
        )]
    }

    fn read(&self, asked: &ReadingAsked<'_>) -> Result<Reading, Refusal> {
        match asked.query {
            ROWS => self.rows(asked),
            other => Err(Refusal::new(RefusalCode::UnknownOperation).with("got", other)),
        }
    }
}
