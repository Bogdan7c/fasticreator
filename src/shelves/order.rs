//! О чём просят хозяина полок и чем просьба кончается. Слова одни для окна, службы и чужих программ.
use super::from_document::Content;
use crate::{
    lut_file::LutFileError, model::project::TemplateMark, personal_file::IfTaken,
    template_shelf::TemplateProblem,
};
use color::Lut;
use effect_catalog::EffectFiles;
use property::Id;
use protocol::{ShelfItem, ShelfName};
use std::{path::PathBuf, sync::Arc};

/// Просьба.
#[derive(Debug, Clone)]
pub struct Order {
    pub deed: Deed,
    /// Версия полок, которую видел просящий. С тех пор названную вещь меняли — отказ.
    pub expected: Option<u64>,
}

impl From<Deed> for Order {
    fn from(deed: Deed) -> Self {
        Self {
            deed,
            expected: None,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Deed {
    Put {
        item: ShelfItem,
        content: Box<Content>,
        if_taken: IfTaken,
    },
    Rename {
        shelf: ShelfName,
        item: ShelfItem,
        to: String,
        if_taken: IfTaken,
    },
    Remove {
        shelf: ShelfName,
        item: ShelfItem,
    },
    /// Положить на полку файл, который лежит в другом месте; эффект — это папка.
    Import {
        shelf: ShelfName,
        from: PathBuf,
        if_taken: IfTaken,
    },
    /// Положить копию в папку `into`. Чужого там не трогают: занятое имя получает номер.
    Export {
        what: Exported,
        into: PathBuf,
    },
    /// Прочесть таблицу цвета из файла, который выбрал человек: на полку она не ложится.
    ReadTable {
        file: PathBuf,
    },
    /// Завести папку шаблонов и назвать её: человек кладёт в неё файлы сам, а до первого шаблона её нет. Только для окна: программе пустая папка ни к
    /// чему, `shelf.put` и `shelf.import` заводят её сами.
    PrepareTemplatesFolder,
    /// Уронить исполнение: проверка смотрит, что после этого остаётся.
    #[cfg(test)]
    Panic,
}

#[derive(Debug, Clone)]
pub enum Exported {
    Item {
        shelf: ShelfName,
        item: ShelfItem,
    },
    /// Эффект, которого на полке может и не быть: он стоит в монтаже или встроен в программу.
    Effect {
        id: Id,
        files: EffectFiles,
    },
}

/// Просьбу исполнили.
#[derive(Debug, Clone, PartialEq)]
pub struct Done {
    /// Версия полок после неё.
    pub version: u64,
    /// Под каким именем вещь теперь лежит. `None` — просьба была не о вещи на полке.
    pub item: Option<ShelfItem>,
    /// Стала ли полка другой. `false` — всё уже было так, как просили.
    pub is_changed: bool,
    pub also: Also,
}

/// Что ещё стоит знать просившему.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Also {
    #[default]
    Nothing,
    Template {
        /// Этой отметкой графика помнит свой шаблон.
        mark: TemplateMark,
        /// Шрифты, которые приложить не позволила лицензия.
        left_fonts: Vec<String>,
    },
    Font {
        families: Vec<String>,
        /// Почему не вышло сохранить копию. Шрифт работает, но после перезапуска его не будет.
        unsaved: Option<String>,
    },
    /// Куда легло или убрано.
    Place(PathBuf),
    Table(Arc<Lut>),
}

/// Почему просьбу не исполнили. Полка при этом такая же, как была.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotDone {
    /// Имя пустое, слишком длинное или не годится этой полке.
    BadName,
    NotThere(ShelfItem),
    /// Под этим именем лежит другое.
    Taken(ShelfItem),
    /// Вещь меняли после версии, которую видел просящий.
    MovedOn {
        version: u64,
        item: ShelfItem,
    },
    /// Эта полка так не умеет.
    Cannot,
    /// В этом месте монтажа такого нет.
    NothingToTake,
    /// Файла полки не разобрать, и его не трогали.
    Damaged {
        path: PathBuf,
        why: String,
    },
    NotRead {
        path: PathBuf,
        why: String,
    },
    NotWritten {
        path: PathBuf,
        why: String,
    },
    /// Графику не собрать в шаблон. Словами того, кто собирал.
    NotPacked(String),
    /// Держать такое негде.
    Nowhere,
    WrongFile {
        file: PathBuf,
        why: WrongFile,
    },
    /// Программа заканчивает.
    Ending,
    /// Исполнение сорвалось из-за ошибки в самой программе.
    Broken,
}

/// Почему файл не годится полке.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrongFile {
    Unreadable(String),
    NotAFont,
    Table(LutFileError),
    Template(TemplateProblem),
    /// Слова для автора эффекта.
    Effect(String),
}

/// Номер просьбы окна: с ним приходит ответ.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ticket(pub(super) u64);

/// Вещь без эффекта: так их зовут на всех полках, кроме наборов настроек.
pub fn named(name: impl Into<String>) -> ShelfItem {
    ShelfItem {
        effect: None,
        name: name.into(),
    }
}
