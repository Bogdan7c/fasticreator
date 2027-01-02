//! Кто из полок исполняет просьбу. Окну и чужим программам достаётся одно и то же.
use super::{Seen, ShelvesHome, lists::Glance};
use crate::{
    lut_file::read_lut,
    shelves::{
        from_document::Content,
        order::{Also, Deed, Done, Exported, NotDone, Order, WrongFile},
        records::Layout,
    },
};
use kernel::Cause;
use protocol::{ShelfItem, ShelfName};
use std::path::Path;

impl ShelvesHome {
    pub(super) fn carry_out(&self, order: Order, cause: Cause) -> Result<Done, NotDone> {
        let Order { deed, expected } = order;
        let terms = (expected, cause);
        match deed {
            Deed::Put {
                item,
                content,
                if_taken,
            } => {
                let shelf = content.shelf();
                self.meet(shelf);
                match (Layout::of(shelf), *content) {
                    (Some(layout), content) => {
                        self.put_record(layout, item, &content, if_taken, terms)
                    }
                    (None, Content::Effect(files)) => {
                        self.put_effect(&item, &files, if_taken, terms)
                    }
                    (None, Content::Template(parcel)) => {
                        self.put_template(&item, parcel, if_taken, terms)
                    }
                    _ => Err(NotDone::Cannot),
                }
            }
            Deed::Rename {
                shelf,
                item,
                to,
                if_taken,
            } => {
                self.meet(shelf);
                match (Layout::of(shelf), shelf) {
                    (Some(layout), _) => self.rename_record(layout, item, &to, if_taken, terms),
                    (None, ShelfName::Templates) => {
                        self.rename_template(&item, &to, if_taken, terms)
                    }
                    _ => Err(NotDone::Cannot),
                }
            }
            Deed::Remove { shelf, item } => {
                self.meet(shelf);
                match (Layout::of(shelf), shelf) {
                    (Some(layout), _) => self.remove_record(layout, item, terms),
                    (None, ShelfName::Templates) => self.remove_template(&item, terms),
                    _ => Err(NotDone::Cannot),
                }
            }
            Deed::Import {
                shelf,
                from,
                if_taken,
            } => {
                self.meet(shelf);
                match shelf {
                    ShelfName::Effects => self.import_effect(&from, if_taken, terms),
                    ShelfName::Luts => self.import_table(&from, if_taken, terms),
                    ShelfName::Templates => self.import_template(&from, if_taken, terms),
                    ShelfName::Fonts => self.import_font(&from, if_taken, terms),
                    _ => Err(NotDone::Cannot),
                }
            }
            Deed::Export { what, into } => {
                if let Exported::Item { shelf, .. } = &what {
                    self.meet(*shelf);
                }
                self.export(what, &into)
            }
            Deed::ReadTable { file } => self.table_from(&file),
            Deed::PrepareTemplatesFolder => self.prepare_templates_folder(),
            #[cfg(test)]
            Deed::Panic => panic!("проверка роняет исполнение"),
        }
    }

    /// Снимок, в котором эта полка уже прочитана: служба могла ещё не заглядывать в папку.
    pub(in crate::shelves) fn shown(&self, shelf: ShelfName) -> Seen {
        self.meet(shelf);
        self.seen()
    }

    /// Читает полку, если с ней ещё не знакомы. Второй раз не делает ничего.
    pub(super) fn meet(&self, shelf: ShelfName) {
        if self.known().index.contains_key(&shelf) {
            return;
        }
        // Не дописано ли ещё увиденное, проверит тот, кто смотрит на полку постоянно.
        let _maybe_unfinished = match Layout::of(shelf) {
            Some(layout) => self.look_at_list(layout, Glance::AtOnce),
            None => match shelf {
                ShelfName::Effects | ShelfName::Luts => self.look_at_effects(),
                ShelfName::Templates => self.meet_templates(),
                _ => self.look_at_fonts(),
            },
        };
    }

    /// Таблица цвета с полки.
    pub(in crate::shelves) fn table(&self, item: &ShelfItem) -> Result<Done, NotDone> {
        let known = self.shown(ShelfName::Luts).contents;
        let mut all = known.effects.luts.all().iter();
        let own = all.find(|own| own.place() == item.name);
        let own = own.ok_or_else(|| NotDone::NotThere(item.clone()))?;
        self.table_from(own.path())
    }

    fn table_from(&self, file: &Path) -> Result<Done, NotDone> {
        let table = read_lut(file).map_err(|error| NotDone::WrongFile {
            file: file.to_owned(),
            why: WrongFile::Table(error),
        })?;
        Ok(Done {
            version: self.known().version,
            item: None,
            is_changed: false,
            also: Also::Table(table),
        })
    }
}
