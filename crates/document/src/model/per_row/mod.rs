//! Одна графика — много строк: какая колонка наполняет какую ручку, что получится из строки и что с ней
//! не так.
//!
//! Модуль ничего не меняет в проекте и не ходит на диск: файлы картинок показывает вызывающий.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `checking` | Строка целиком: её картинка и слова, которые не помещаются |
//! | `matching` | Какую колонку взять ручке, если человек не выбрал сам |
//! | `names` | Имя файла каждой строки по образцу |
mod checking;
mod matching;
mod names;

pub use checking::{RowCheck, Whereabouts, media_at};
pub use matching::matched_columns;
pub use names::{NameTemplate, usual_template};

use super::{
    ids::{ClipId, MediaId},
    outside::{FaceKnob, OutsideValue},
    repaint::Shade,
    table::Table,
};
use property::{Id, Knob, KnobKind, KnobValue};
use sheets::{Reading, is_error};
use std::path::PathBuf;

/// Ручка графики и колонка, из которой берутся её значения. `None` — ручка остаётся, как есть.
#[derive(Debug, Clone, PartialEq)]
pub struct Field {
    pub knob: FaceKnob,
    pub column: Option<usize>,
}

/// Может ли ячейка таблицы задать эту ручку. Кривую или градиент словом не напишешь.
pub fn is_fillable(knob: &FaceKnob) -> bool {
    knob.knob.as_ref().is_none_or(|knob| {
        matches!(
            knob.kind(),
            KnobKind::Number(_) | KnobKind::Flag { .. } | KnobKind::Choice(_) | KnobKind::Color(_)
        )
    })
}

/// Где нашлась картинка, названная в ячейке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FoundPicture {
    InLibrary(MediaId),
    /// Файл есть на диске, но в библиотеку его ещё не ввезли.
    OnDisk(PathBuf),
    Missing,
    /// Лежит ли она на диске, неизвестно: на него ещё не смотрели или смотреть не дали.
    Unseen,
}

/// Что не так со строкой.
#[derive(Debug, Clone, PartialEq)]
pub enum Trouble {
    /// Буквы ужмутся до стольких процентов.
    Shrinks {
        knob: String,
        percent: u32,
    },
    /// Слова вылезут за край кадра.
    BeyondFrame {
        knob: String,
    },
    Empty {
        knob: String,
    },
    PictureMissing {
        file: String,
    },
    /// Есть ли такая картинка, неизвестно.
    PictureUnseen {
        file: String,
    },
    /// Картинку надо сначала ввезти.
    PictureOutside {
        file: PathBuf,
    },
    /// Число можно понять двояко: сначала надо сказать, что в таблице значит запятая.
    TwoWays {
        knob: String,
        cell: String,
    },
    /// В ячейке ошибка электронной таблицы: на экране `#REF!` не нужен никому.
    SpreadsheetError {
        knob: String,
        cell: String,
    },
    /// В ячейке не то, чего ждёт ручка.
    Unreadable {
        knob: String,
        cell: String,
    },
}

impl Trouble {
    /// Нельзя ли из-за этого сделать строку. Ужатые или обрезанные буквы и пустое место — повод взглянуть, а не отказ.
    pub const fn stops_the_row(&self) -> bool {
        match self {
            Self::Shrinks { .. } | Self::BeyondFrame { .. } | Self::Empty { .. } => false,
            Self::PictureMissing { .. }
            | Self::PictureUnseen { .. }
            | Self::PictureOutside { .. }
            | Self::TwoWays { .. }
            | Self::SpreadsheetError { .. }
            | Self::Unreadable { .. } => true,
        }
    }
}

/// Значения одной строки для ручек графики.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowFill {
    pub values: Vec<(Id, OutsideValue)>,
    pub troubles: Vec<Trouble>,
}

impl RowFill {
    pub fn is_ready(&self) -> bool {
        !self.troubles.iter().any(Trouble::stops_the_row)
    }
}

/// Готовая строка: что поставить на графику `clip`.
#[derive(Debug, Clone, PartialEq)]
pub struct FilledRow {
    pub clip: ClipId,
    pub values: Vec<(Id, OutsideValue)>,
}

/// Читает строку `row`. `find_picture` знает, где лежит картинка с таким именем.
pub fn fill_row(
    fields: &[Field],
    table: &Table,
    row: usize,
    find_picture: &dyn Fn(&str) -> FoundPicture,
) -> RowFill {
    let mut fill = RowFill::default();
    for Field { knob, column } in fields {
        let Some(column) = *column else {
            continue;
        };
        let cell = table.sheet().cell(row, column).trim();
        let unreadable = || Trouble::Unreadable {
            knob: knob.name.clone(),
            cell: cell.to_owned(),
        };
        if cell.is_empty() {
            fill.troubles.push(Trouble::Empty {
                knob: knob.name.clone(),
            });
            // Пустой текст — это тоже текст, а у картинки и числа остаётся своё.
            if matches!(knob.home, OutsideValue::Words(_)) {
                fill.values
                    .push((knob.id, OutsideValue::Words(String::new())));
            }
            continue;
        }
        if is_error(cell) {
            fill.troubles.push(Trouble::SpreadsheetError {
                knob: knob.name.clone(),
                cell: cell.to_owned(),
            });
            continue;
        }
        let is_number = matches!(
            knob.knob.as_ref().map(Knob::kind),
            Some(KnobKind::Number(_))
        );
        if is_number && matches!(table.reading(row, column), Reading::TwoWays { .. }) {
            fill.troubles.push(Trouble::TwoWays {
                knob: knob.name.clone(),
                cell: cell.to_owned(),
            });
            continue;
        }
        let value = match (&knob.home, &knob.knob) {
            (OutsideValue::Words(_), _) => Ok(OutsideValue::Words(cell.to_owned())),
            (OutsideValue::Picture(_), _) => match find_picture(cell) {
                FoundPicture::InLibrary(media) => Ok(OutsideValue::Picture(media)),
                FoundPicture::OnDisk(file) => Err(Trouble::PictureOutside { file }),
                FoundPicture::Missing => Err(Trouble::PictureMissing {
                    file: cell.to_owned(),
                }),
                FoundPicture::Unseen => Err(Trouble::PictureUnseen {
                    file: cell.to_owned(),
                }),
            },
            (OutsideValue::Knob(_), Some(described)) => {
                read_value(described, table.reading(row, column), cell)
                    .map(OutsideValue::Knob)
                    .ok_or_else(unreadable)
            }
            (OutsideValue::Knob(_), None) => Err(unreadable()),
        };
        match value {
            Ok(value) => fill.values.push((knob.id, value)),
            Err(trouble) => fill.troubles.push(trouble),
        }
    }
    fill
}

/// Значение ручки, записанное в ячейке. `None` — там что-то другое.
fn read_value(knob: &Knob, reading: Reading, cell: &str) -> Option<KnobValue> {
    let value = match knob.kind() {
        KnobKind::Number(_) => match reading {
            Reading::Number(value) => KnobValue::Number(value as f32),
            Reading::Nothing | Reading::TwoWays { .. } => return None,
        },
        KnobKind::Flag { .. } => KnobValue::Flag(match cell.to_lowercase().as_str() {
            "yes" | "true" | "on" | "1" => true,
            "no" | "false" | "off" | "0" => false,
            _ => return None,
        }),
        KnobKind::Choice(choice) => {
            let is_named = |name: &str| name.to_lowercase() == cell.to_lowercase();
            let mut options = choice.options().iter();
            let option =
                options.find(|option| is_named(&option.name) || is_named(option.id.as_str()));
            KnobValue::Choice(option?.id)
        }
        KnobKind::Color(_) => KnobValue::Color(Shade::from_label(cell)?.color()),
        _ => return None,
    };
    knob.accepted(&value)
}

#[cfg(test)]
mod tests;
