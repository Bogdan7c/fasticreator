//! Полки-списки у хозяина: чтение файла, правка одной записи и взгляд на то, что в него записали другие.
use super::{ShelvesHome, clean, lock, not_written, print_of};
use crate::{
    personal_file::{self, IfTaken, Next, NoPlace, Unwritten},
    shelves::{
        from_document::Content,
        order::{Also, Done, NotDone},
        records::{Drawer, Edit, Edited, Layout, Records},
    },
};
use document::file_stamp::FileStamp;
use kernel::Cause;
use protocol::ShelfItem;
use serde_json::Value;
use std::{fs, io::ErrorKind, path::Path};

/// Как выбирают миг, когда файл читать.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Glance {
    /// Когда он перестал меняться: редакторы текста пишут не мигом.
    WhenSettled,
    /// Сейчас: с полкой ещё не знакомы.
    AtOnce,
}

/// Запись полки, какой она ляжет в файл. `None` — эта вещь лежит не в списке.
pub(super) fn record_of(name: &str, content: &Content) -> Option<Value> {
    Some(match content {
        Content::Preset(values) => crate::effect_presets::record(name, values),
        Content::Curve(easing) => crate::curve_shelf::record(name, *easing),
        Content::Style { style, motions } => crate::title_styles::record(name, style, motions),
        Content::Effect(_) | Content::Template(_) => return None,
    })
}

impl ShelvesHome {
    pub(super) fn put_record(
        &self,
        layout: Layout,
        item: ShelfItem,
        content: &Content,
        if_taken: IfTaken,
        (expected, cause): (Option<u64>, Cause),
    ) -> Result<Done, NotDone> {
        let name = clean(&item.name)?;
        let record = record_of(&name, content).ok_or(NotDone::Cannot)?;
        let edit = Edit::Put {
            item: ShelfItem { name, ..item },
            record,
            if_taken,
        };
        self.edit_list(layout, &edit, expected, &cause)
    }

    pub(super) fn rename_record(
        &self,
        layout: Layout,
        item: ShelfItem,
        to: &str,
        if_taken: IfTaken,
        (expected, cause): (Option<u64>, Cause),
    ) -> Result<Done, NotDone> {
        let to = clean(to)?;
        let edit = Edit::Rename { item, to, if_taken };
        self.edit_list(layout, &edit, expected, &cause)
    }

    /// Убранного из списка нигде не остаётся: так эти полки работали всегда.
    pub(super) fn remove_record(
        &self,
        layout: Layout,
        item: ShelfItem,
        (expected, cause): (Option<u64>, Cause),
    ) -> Result<Done, NotDone> {
        self.edit_list(layout, &Edit::Remove { item }, expected, &cause)
    }

    fn edit_list(
        &self,
        layout: Layout,
        edit: &Edit,
        expected: Option<u64>,
        cause: &Cause,
    ) -> Result<Done, NotDone> {
        let mut drawer = lock(self.drawer(layout));
        let Drawer { path, kept, .. } = &mut *drawer;
        let edited = match path {
            None => {
                let mut file = kept.clone();
                let edited = self.edit_file((layout, None), &mut file, edit, expected)?;
                *kept = file.clone();
                (edited, Some(file))
            }
            Some(path) => {
                let path = path.clone();
                let written = personal_file::rewrite(&path, |text| {
                    let mut file = match text {
                        Some(text) => read_json(&path, &text)?,
                        None => layout.empty(),
                    };
                    let edited =
                        self.edit_file((layout, Some(&path)), &mut file, edit, expected)?;
                    if !edited.is_changed {
                        return Ok(Next {
                            text: None,
                            out: (edited, None),
                        });
                    }
                    let text = serde_json::to_string_pretty(&file);
                    let text = text.map_err(|error| not_written(&path, &error))?;
                    Ok(Next {
                        text: Some(text),
                        out: (edited, Some(file)),
                    })
                });
                let written = written.map_err(|why| explained(&path, why));
                if let Err(about @ (NotDone::Damaged { .. } | NotDone::NotRead { .. })) = &written {
                    self.complain(layout.shelf(), about.clone());
                }
                written?
            }
        };
        let (Edited { item, is_changed }, file) = edited;
        // Файл ещё раз прочтёт следующий взгляд: между нашей записью и этой строкой его мог успеть сменить сосед. Своё он узнает по
        // содержимому и чужим не сочтёт.
        (drawer.seen, drawer.glimpsed) = (None, None);
        // Записано то, что уже разобрали: второй раз оно прочтётся так же.
        let version = match file {
            Some(file) => self.accept_list(layout, drawer.path.as_deref(), &file, cause)?,
            None => self.known().version,
        };
        Ok(Done {
            version,
            item: Some(item),
            is_changed,
            also: Also::Nothing,
        })
    }

    /// Правит содержимое файла в памяти: сперва принимает то, что в него записали другие.
    fn edit_file(
        &self,
        (layout, path): (Layout, Option<&Path>),
        file: &mut Value,
        edit: &Edit,
        expected: Option<u64>,
    ) -> Result<Edited, NotDone> {
        self.accept_list(layout, path, file, &Cause::kernel())?;
        self.check_version(layout.shelf(), &edit.about(), expected)?;
        let edited = edit.apply(layout, file)?;
        // Негодная запись закрыла бы полку целиком, поэтому до диска она не доходит.
        let is_good = layout.parse(file);
        is_good.map_err(|why| not_written(path.unwrap_or(Path::new("")), &why))?;
        Ok(edited)
    }

    /// Показывает содержимое файла всем. Отдаёт версию полок. Разобрать его нельзя — всё остаётся прежним.
    fn accept_list(
        &self,
        layout: Layout,
        path: Option<&Path>,
        file: &Value,
        cause: &Cause,
    ) -> Result<u64, NotDone> {
        let records = layout.parse(file).map_err(|why| NotDone::Damaged {
            path: path.map(Path::to_owned).unwrap_or_default(),
            why,
        })?;
        let index = layout.items(file).into_iter();
        let index = index.map(|(item, record)| (item, print_of(record.to_string())));
        let index = index.collect();
        Ok(
            self.accept(layout.shelf(), index, cause, |contents| match records {
                Records::Presets(presets) => contents.presets = presets,
                Records::Curves(curves) => contents.curves = curves,
                Records::Styles(styles) => contents.styles = styles,
            }),
        )
    }

    /// Смотрит, не записал ли файл полки кто-то другой.
    pub(super) fn look_at_list(&self, layout: Layout, glance: Glance) {
        let mut drawer = lock(self.drawer(layout));
        let Some(path) = drawer.path.clone() else {
            if glance == Glance::AtOnce {
                let _ = self.accept_list(layout, None, &drawer.kept, &Cause::kernel());
            }
            return;
        };
        let now = FileStamp::at(&path);
        let was_glimpsed = std::mem::replace(&mut drawer.glimpsed, now) == now;
        if glance == Glance::WhenSettled && (now == drawer.seen || !was_glimpsed) {
            return;
        }
        drawer.seen = now;
        let file = match fs::read_to_string(&path) {
            Ok(text) => read_json(&path, &text),
            Err(error) if error.kind() == ErrorKind::NotFound => {
                // Файла нет — на полке пусто. А если ссылка ведёт в никуда, то не пусто, а не достать.
                match personal_file::real_place(&path) {
                    Ok(_) => Ok(layout.empty()),
                    Err(why) => Err(unreachable(&path, why)),
                }
            }
            Err(error) => Err(unread(&path, &error)),
        };
        let read =
            file.and_then(|file| self.accept_list(layout, Some(&path), &file, &Cause::kernel()));
        if let Err(about) = read {
            self.complain(layout.shelf(), about);
        }
    }

    fn drawer(&self, layout: Layout) -> &std::sync::Mutex<Drawer> {
        &self.0.drawers[&layout.shelf()]
    }
}

fn read_json(path: &Path, text: &str) -> Result<Value, NotDone> {
    serde_json::from_str(text).map_err(|error| NotDone::Damaged {
        path: path.to_owned(),
        why: error.to_string(),
    })
}

/// Не текст вовсе — это испорченный файл, а остальное может пройти само.
fn unread(path: &Path, error: &std::io::Error) -> NotDone {
    let (path, why) = (path.to_owned(), error.to_string());
    match error.kind() {
        ErrorKind::InvalidData => NotDone::Damaged { path, why },
        _ => NotDone::NotRead { path, why },
    }
}

fn unreachable(path: &Path, why: NoPlace) -> NotDone {
    let why = match why {
        NoPlace::LinkLeadsNowhere { .. } => LEADS_NOWHERE.to_owned(),
        NoPlace::Unreachable(error) => error.to_string(),
    };
    NotDone::NotRead {
        path: path.to_owned(),
        why,
    }
}

/// Куда ведёт ссылка, не говорим: эти слова видит и чужая программа.
const LEADS_NOWHERE: &str = "it is a link, and nothing is at its end";

fn explained(path: &Path, why: Unwritten<NotDone>) -> NotDone {
    match why {
        Unwritten::Refused(why) => why,
        Unwritten::NotRead(error) => unread(path, &error),
        Unwritten::LinkLeadsNowhere { .. } => not_written(path, &LEADS_NOWHERE),
        Unwritten::NotWritten(error) => not_written(path, &error),
    }
}
