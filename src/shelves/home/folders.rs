//! Полки-папки у хозяина: свои эффекты вместе с таблицами цвета, шаблоны и шрифты.
//!
//! Любая правка идёт под замком папки: прочесть, что в ней лежит сейчас, принять чужие перемены, свериться и только тогда положить своё.
//! Чужого здесь не заменяют никогда, кроме шаблона, который велели заменить и который с тех пор не сменился.
use super::{Credit, Index, ShelvesHome, clean, lock, not_written, print_of};
use crate::{
    atomic_file::{new_draft, settle},
    disk_news::{Found, Places},
    effect_library::{self, EffectFolder, Snapshot, is_id_taken, put_effect_folder, read_alone},
    font_shelf::ShelfError,
    lut_file::read_lut,
    model::project::Project,
    personal_file::{FOLDER_LOCK, IfTaken, NAMESAKES, holds, keep_file, take_turn},
    shelves::order::{Also, Done, Exported, NotDone, WrongFile, named},
    template_shelf::{
        SavedTemplate, ShelvedTemplate, TemplateError, TemplateFolder, TemplateShelf, landing_name,
        place_of,
    },
};
use document::file_lock::FileLock;
use effect_catalog::{Effect, EffectFiles};
use kernel::Cause;
use lettering::read_font;
use property::Id;
use protocol::{ShelfItem, ShelfName};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Instant,
};

/// С какой версией сверяться и чья это просьба.
type Terms = (Option<u64>, Cause);

const fn found(is_restless: bool) -> Found {
    if is_restless {
        Found::Change
    } else {
        Found::Same
    }
}

impl ShelvesHome {
    /// Кладёт эффект новой папкой под именем `id`. Имя внутри описания становится таким же.
    pub(super) fn put_effect(
        &self,
        item: &ShelfItem,
        files: &EffectFiles,
        if_taken: IfTaken,
        (expected, cause): Terms,
    ) -> Result<Done, NotDone> {
        let id = Id::new(clean(&item.name)?.as_str()).ok_or(NotDone::BadName)?;
        let mut folder = lock(&self.0.effects);
        let folder = folder.as_mut().ok_or(NotDone::Nowhere)?;
        let home = folder.path().to_owned();
        let _turn = turn_in(&home)?;
        let known = self.look_in(folder, Credit::Whole(&Cause::kernel()));
        self.check_version(ShelfName::Effects, &[named(id.as_str())], expected)?;
        let wrong = |why: String| NotDone::WrongFile {
            file: PathBuf::from(id.as_str()),
            why: WrongFile::Effect(why),
        };
        // Тот же самый уже лежит: повтор просьбы ничего не портит.
        let same = known.effects.iter().find(|own| {
            let own = own.effect.as_ref();
            own.is_ok_and(|own| own.id() == id && own.files() == files)
        });
        if let Some(same) = same {
            return Ok(Done {
                version: self.known().version,
                item: Some(named(&same.folder)),
                is_changed: false,
                also: Also::Place(same.path.clone()),
            });
        }
        let id = match (is_id_taken(id, &known.effects), if_taken) {
            (false, _) => id,
            (true, IfTaken::AddNumber) => {
                free_id(id, &known).ok_or_else(|| NotDone::Taken(named(id.as_str())))?
            }
            // Папку эффекта человек правит руками, и лежит в ней не только то, что знает программа.
            (true, IfTaken::Refuse | IfTaken::Replace) => {
                return Err(NotDone::Taken(named(id.as_str())));
            }
        };
        let effect = Effect::from_files(files.clone()).map_err(|error| wrong(error.to_string()))?;
        let files = match effect.id() == id {
            true => files.clone(),
            false => {
                let renamed = files.renamed(id, effect.name());
                renamed.map_err(|error| wrong(error.to_string()))?
            }
        };
        let place = put_effect_folder(&home, id.as_str(), &files)
            .map_err(|error| not_written(&home, &error))?;
        let own = named(place.file_name().unwrap_or_default().to_string_lossy());
        let credit = Credit::Only(&cause, ShelfName::Effects, std::slice::from_ref(&own));
        self.look_in(folder, credit);
        Ok(Done {
            version: self.known().version,
            item: Some(own),
            is_changed: true,
            also: Also::Place(place),
        })
    }

    pub(super) fn import_effect(
        &self,
        from: &Path,
        if_taken: IfTaken,
        terms: Terms,
    ) -> Result<Done, NotDone> {
        let wrong = |why: String| NotDone::WrongFile {
            file: from.to_owned(),
            why: WrongFile::Effect(why),
        };
        let files = read_alone(from).map_err(wrong)?;
        let id = Effect::from_files(files.clone()).map_err(|error| wrong(error.to_string()))?;
        self.put_effect(&named(id.id().as_str()), &files, if_taken, terms)
    }

    pub(super) fn import_table(
        &self,
        from: &Path,
        if_taken: IfTaken,
        (expected, cause): Terms,
    ) -> Result<Done, NotDone> {
        let wrong = |why| NotDone::WrongFile {
            file: from.to_owned(),
            why,
        };
        // Негодную таблицу на полку не кладут: о ней говорят сразу.
        read_lut(from).map_err(|error| wrong(WrongFile::Table(error)))?;
        let bytes =
            fs::read(from).map_err(|error| wrong(WrongFile::Unreadable(error.to_string())))?;
        let name = from.file_name().map(Path::new).unwrap_or(from);
        // По расширению таблицу и находят в папке.
        if !effect_library::is_table(name) {
            return Err(NotDone::BadName);
        }
        let mut folder = lock(&self.0.effects);
        let folder = folder.as_mut().ok_or(NotDone::Nowhere)?;
        let home = folder.path().to_owned();
        self.look_in(folder, Credit::Whole(&Cause::kernel()));
        let item = named(name.to_string_lossy());
        self.check_version(ShelfName::Luts, std::slice::from_ref(&item), expected)?;
        let kept = keep_file(&home, name, &bytes, if_taken);
        let kept = kept.map_err(|error| not_written(&home, &error))?;
        let kept = kept.ok_or(NotDone::Taken(item))?;
        let own = named(name_of(&kept.path));
        let credit = Credit::Only(&cause, ShelfName::Luts, std::slice::from_ref(&own));
        self.look_in(folder, credit);
        Ok(Done {
            version: self.known().version,
            item: Some(own),
            is_changed: kept.is_new,
            also: Also::Place(kept.path),
        })
    }

    pub(super) fn import_font(
        &self,
        from: &Path,
        if_taken: IfTaken,
        (expected, cause): Terms,
    ) -> Result<Done, NotDone> {
        let wrong = |why| NotDone::WrongFile {
            file: from.to_owned(),
            why,
        };
        if self.fonts_folder().is_none() {
            return Err(NotDone::Nowhere);
        }
        let bytes = read_font(from);
        let bytes = bytes.map_err(|error| wrong(WrongFile::Unreadable(error.to_string())))?;
        let item = named(name_of(from));
        let mut folder = lock(&self.0.font_folder);
        self.look_at_fonts_in(&mut folder, Credit::Whole(&Cause::kernel()));
        self.check_version(ShelfName::Fonts, std::slice::from_ref(&item), expected)?;
        // Другой шрифт под этим именем: подключать новый, не разобравшись, нельзя — забрать его обратно каталог не умеет.
        if if_taken != IfTaken::AddNumber
            && let Some(place) = self.fonts_folder().map(|home| home.join(name_of(from)))
            && place.is_file()
            && holds(&place, &bytes).is_ok_and(|is_the_same| !is_the_same)
        {
            return Err(NotDone::Taken(item));
        }
        let added = self.0.places.fonts.take(from, bytes, &self.0.fonts);
        let added = added.map_err(|ShelfError::WrongFile(_)| wrong(WrongFile::NotAFont))?;
        if let Some(kept) = &added.kept {
            folder.trust(&kept.path);
            let own = named(name_of(&kept.path));
            let credit = Credit::Only(&cause, ShelfName::Fonts, std::slice::from_ref(&own));
            self.look_at_fonts_in(&mut folder, credit);
        }
        Ok(Done {
            version: self.known().version,
            item: added.kept.as_ref().map(|kept| named(name_of(&kept.path))),
            is_changed: added.kept.as_ref().is_none_or(|kept| kept.is_new),
            also: Also::Font {
                families: added.families,
                unsaved: added.unsaved.map(|error| error.to_string()),
            },
        })
    }

    pub(super) fn put_template(
        &self,
        item: &ShelfItem,
        parcel: Project,
        if_taken: IfTaken,
        terms: Terms,
    ) -> Result<Done, NotDone> {
        let name = clean(&item.name)?;
        // Имя файла бывает проще имени, о котором просят.
        let names = [item.name.clone(), landing_name(&name)];
        self.change_templates(&names, terms, |folder, former| match former {
            Some(former) if if_taken == IfTaken::Replace => {
                folder.save_edition(&former.path, parcel)
            }
            Some(_) if if_taken == IfTaken::Refuse => Err(TemplateError::Taken),
            _ => folder.save(&name, parcel, if_taken),
        })
    }

    pub(super) fn import_template(
        &self,
        from: &Path,
        if_taken: IfTaken,
        terms: Terms,
    ) -> Result<Done, NotDone> {
        // Имя вещи на полке — не имя присланного файла: у прежнего имени программы это другая вещь.
        let name = from.file_stem().unwrap_or_default().to_string_lossy();
        let names = [landing_name(&name)];
        let done = self.change_templates(&names, terms, |folder, former| {
            let former = former.filter(|_| if_taken == IfTaken::Replace);
            folder.import(from, former.map(|former| former.path.as_path()), if_taken)
        });
        done.map_err(|why| match why {
            NotDone::WrongFile { why, .. } => NotDone::WrongFile {
                file: from.to_owned(),
                why,
            },
            why => why,
        })
    }

    pub(super) fn rename_template(
        &self,
        item: &ShelfItem,
        to: &str,
        if_taken: IfTaken,
        terms: Terms,
    ) -> Result<Done, NotDone> {
        let to = clean(to)?;
        self.with_template(item, terms, |folder, own| {
            let path = folder.rename(&own.path, &to, if_taken);
            let path = path.map_err(|why| (why, named(&to)))?;
            Ok((path, Also::Nothing))
        })
    }

    /// Убранный шаблон не стирают: он уходит в папку убранного рядом с остальными.
    pub(super) fn remove_template(&self, item: &ShelfItem, terms: Terms) -> Result<Done, NotDone> {
        self.with_template(item, terms, |folder, own| {
            let place = folder.remove(&own.path);
            let place = place.map_err(|why| (why, item.clone()))?;
            Ok((own.path.clone(), Also::Place(place)))
        })
    }

    fn with_template(
        &self,
        item: &ShelfItem,
        (expected, cause): Terms,
        deed: impl FnOnce(
            &mut TemplateFolder,
            &ShelvedTemplate,
        ) -> Result<(PathBuf, Also), (TemplateError, ShelfItem)>,
    ) -> Result<Done, NotDone> {
        let mut folder = lock(&self.0.templates);
        let folder = folder.as_mut().ok_or(NotDone::Nowhere)?;
        let home = folder.path().to_owned();
        let _turn = turn_in(&home)?;
        let known = self.look_closely(folder, std::slice::from_ref(&item.name));
        let own = find(&known, &item.name).ok_or_else(|| NotDone::NotThere(item.clone()))?;
        self.check_version(ShelfName::Templates, std::slice::from_ref(item), expected)?;
        let before = self.known().version;
        let done = deed(folder, own);
        let (path, also) = done.map_err(|(why, about)| self.unpacked(why, &home, about))?;
        // Переименование трогает две вещи: прежнюю и новую.
        let touched = [item.clone(), template_at(&path)];
        let credit = Credit::Only(&cause, ShelfName::Templates, &touched);
        let version = self.known_after(folder, credit);
        Ok(Done {
            version,
            item: Some(template_at(&path)),
            is_changed: version != before,
            also,
        })
    }

    /// Кладёт шаблон. Первое из имён назвал просящий, и только лежащее под ним получает `deed`: заменить можно лишь его. Под последним ляжет
    /// новый, и кто бы там ни лежал, он всего лишь занимает место.
    fn change_templates(
        &self,
        names: &[String],
        (expected, cause): Terms,
        deed: impl FnOnce(
            &mut TemplateFolder,
            Option<&ShelvedTemplate>,
        ) -> Result<SavedTemplate, TemplateError>,
    ) -> Result<Done, NotDone> {
        let mut folder = lock(&self.0.templates);
        let folder = folder.as_mut().ok_or(NotDone::Nowhere)?;
        let home = folder.path().to_owned();
        let _turn = turn_in(&home)?;
        let known = self.look_closely(folder, names);
        let former = names.first().and_then(|name| find(&known, name));
        // Место занимает и шаблон прежнего имени программы с той же подписью. Просящему называют его самого: так его можно и заменить.
        let landing = names.last().map(String::as_str).unwrap_or_default();
        let neighbour = || known.all.iter().find(|own| own.name == landing);
        let there = former.or_else(|| find(&known, landing)).or_else(neighbour);
        let item = named(there.map_or_else(|| landing.to_owned(), ShelvedTemplate::place));
        // Названного уже нет — это тоже перемена, и о ней скажут раньше, чем о соседе.
        let about: Vec<_> = names.iter().map(named).chain([item.clone()]).collect();
        self.check_version(ShelfName::Templates, &about, expected)?;
        let before = self.known().version;
        let saved = deed(folder, former);
        let saved = saved.map_err(|why| self.unpacked(why, &home, item))?;
        // Прежняя вещь — дело этой просьбы, только если она её и унесла.
        let gone = former.filter(|own| !own.path.exists());
        let mut touched = vec![template_at(&saved.path)];
        touched.extend(gone.map(|own| named(own.place())));
        let credit = Credit::Only(&cause, ShelfName::Templates, &touched);
        let version = self.known_after(folder, credit);
        Ok(Done {
            version,
            item: Some(template_at(&saved.path)),
            is_changed: version != before,
            also: Also::Template {
                mark: saved.mark,
                left_fonts: saved.left_fonts,
            },
        })
    }

    /// Кладёт копию вещи в чужую папку. Занятое там имя получает номер.
    pub(super) fn export(&self, what: Exported, into: &Path) -> Result<Done, NotDone> {
        let place = match what {
            Exported::Effect { id, files } => put_effect_folder(into, id.as_str(), &files)
                .map_err(|error| not_written(into, &error))?,
            Exported::Item { shelf, item } => {
                let known = self.shown(shelf).contents;
                let missing = || NotDone::NotThere(item.clone());
                match shelf {
                    ShelfName::Effects => {
                        let mut all = known.effects.effects.iter();
                        let own = all.find(|own| own.folder == item.name);
                        let own = own.ok_or_else(missing)?;
                        let effect = own.effect.as_ref();
                        let effect = effect.map_err(|why| NotDone::WrongFile {
                            file: own.path.clone(),
                            why: WrongFile::Effect(why.clone()),
                        })?;
                        put_effect_folder(into, effect.id().as_str(), effect.files())
                            .map_err(|error| not_written(into, &error))?
                    }
                    ShelfName::Luts => {
                        let mut all = known.effects.luts.all().iter();
                        let own = all.find(|own| own.place() == item.name);
                        copy_into(own.ok_or_else(missing)?.path(), into)?
                    }
                    ShelfName::Templates => {
                        let own = find(&known.templates, &item.name);
                        copy_into(&own.ok_or_else(missing)?.path, into)?
                    }
                    // Лицензия многих шрифтов раздавать их не позволяет, а списки читают и без файла.
                    _ => return Err(NotDone::Cannot),
                }
            }
        };
        Ok(Done {
            version: self.known().version,
            item: None,
            is_changed: false,
            also: Also::Place(place),
        })
    }

    /// Папка эффектов со всем, что в ней обходят.
    pub(super) fn places_of_effects(&self) -> Places {
        let mut places = Places::default();
        let folder = lock(&self.0.effects);
        let folders = folder.iter().flat_map(EffectFolder::folders);
        folders.for_each(|folder| places.add_folder(folder));
        places
    }

    /// Когда таблицы обойдут снова, если прошлый взгляд их пропустил. `None` — увидели всё.
    pub(super) fn next_walk_for_luts(&self) -> Option<Instant> {
        lock(&self.0.effects).as_ref()?.next_walk_for_luts()
    }

    pub(super) fn places_of_templates(&self) -> Places {
        let mut places = Places::default();
        let folder = self.templates_folder().into_iter();
        folder.for_each(|folder| places.add_folder(folder));
        places
    }

    pub(super) fn look_at_effects(&self) -> Found {
        let mut folder = lock(&self.0.effects);
        let Some(folder) = folder.as_mut() else {
            for shelf in [ShelfName::Luts, ShelfName::Effects] {
                self.complain(shelf, NotDone::Nowhere);
            }
            return Found::Same;
        };
        if let Some(snapshot) = folder.look() {
            self.accept_effects(Arc::new(snapshot), Credit::Whole(&Cause::kernel()));
        }
        found(folder.is_restless())
    }

    /// То же, но и таблицы ищут сейчас же, сколько бы ни длился прошлый обход: на занятой машине отдых после него растягивается, а проверка ждать не станет.
    #[cfg(test)]
    pub(super) fn look_at_effects_now(&self) {
        let mut folder = lock(&self.0.effects);
        if let Some(folder) = folder.as_mut() {
            self.look_in(folder, Credit::Whole(&Cause::kernel()));
            return;
        }
        drop(folder);
        self.look_at_effects();
    }

    /// [`Deed::PrepareTemplatesFolder`](crate::shelves::Deed).
    pub(super) fn prepare_templates_folder(&self) -> Result<Done, NotDone> {
        let folder = self.templates_folder().ok_or(NotDone::Nowhere)?;
        fs::create_dir_all(folder).map_err(|error| not_written(folder, &error))?;
        Ok(Done {
            version: self.known().version,
            item: None,
            is_changed: false,
            also: Also::Place(folder.to_owned()),
        })
    }

    /// Первый взгляд на папку. Обходят её дважды подряд: шаблон читают, только когда видели его таким же и в прошлый раз.
    pub(super) fn meet_templates(&self) -> Found {
        self.look_at_templates();
        self.look_at_templates()
    }

    pub(super) fn look_at_templates(&self) -> Found {
        let mut folder = lock(&self.0.templates);
        let Some(folder) = folder.as_mut() else {
            self.complain(ShelfName::Templates, NotDone::Nowhere);
            return Found::Same;
        };
        if let Some(shelf) = folder.look() {
            self.accept_templates(Arc::new(shelf), Credit::Whole(&Cause::kernel()));
        }
        found(folder.is_restless())
    }

    pub(super) fn look_at_fonts(&self) -> Found {
        let kernel = Cause::kernel();
        let mut folder = lock(&self.0.font_folder);
        self.look_at_fonts_in(&mut folder, Credit::Whole(&kernel));
        found(folder.is_restless())
    }

    /// Обходит папку прямо сейчас и отдаёт то, что в ней лежит.
    pub(super) fn look_in(&self, folder: &mut EffectFolder, credit: Credit<'_>) -> Arc<Snapshot> {
        if let Some(snapshot) = folder.look_now() {
            self.accept_effects(Arc::new(snapshot), credit);
        }
        self.known().contents.effects.clone()
    }

    fn accept_effects(&self, snapshot: Arc<Snapshot>, credit: Credit<'_>) {
        // Папку не прочесть — на полках остаётся прежнее: пропажа выглядела бы как стёртая работа.
        if let Some(why) = &snapshot.unreadable {
            let path = self.effects_folder().unwrap_or(Path::new("")).to_owned();
            {
                let mut known = self.known();
                let mut shown = Snapshot::clone(&known.contents.effects);
                shown.unreadable = Some(why.clone());
                known.contents.effects = Arc::new(shown);
            }
            let why = why.clone();
            let about = NotDone::NotRead { path, why };
            for shelf in [ShelfName::Luts, ShelfName::Effects] {
                self.complain(shelf, about.clone());
            }
            return;
        }
        let effects = snapshot.effects.iter().map(|own| {
            let print = match &own.effect {
                Ok(effect) => print_of(effect.fingerprint().to_string()),
                Err(why) => print_of(why),
            };
            (named(&own.folder), print)
        });
        let effects: Index = effects.collect();
        let luts = snapshot.luts.all().iter();
        let luts: Index = luts
            .map(|own| (named(own.place()), print_of(own.key())))
            .collect();
        for (shelf, index) in [(ShelfName::Effects, effects), (ShelfName::Luts, luts)] {
            self.accept(shelf, index, credit, |contents| {
                contents.effects = Arc::clone(&snapshot);
            });
        }
    }

    /// Обходит папку, а названные шаблоны читает прямо сейчас, даже если их сменили миг назад: правят и убирают то, что лежит на самом
    /// деле, а не то, что видели прежде.
    fn look_closely(&self, folder: &mut TemplateFolder, names: &[String]) -> Arc<TemplateShelf> {
        folder.hurry(names);
        self.known_after(folder, Credit::Whole(&Cause::kernel()));
        self.known().contents.templates.clone()
    }

    /// Обходит папку шаблонов и отдаёт версию полок после этого.
    fn known_after(&self, folder: &mut TemplateFolder, credit: Credit<'_>) -> u64 {
        if let Some(shelf) = folder.look() {
            self.accept_templates(Arc::new(shelf), credit);
        }
        self.known().version
    }

    fn accept_templates(&self, shelf: Arc<TemplateShelf>, credit: Credit<'_>) {
        let index = shelf.all.iter().map(|own| {
            let print = match &own.content {
                Ok(template) => print_of((template.mark.key, template.mark.edition)),
                Err(why) => print_of(format!("{why:?}")),
            };
            (named(own.place()), print)
        });
        let index: Index = index.collect();
        self.accept(ShelfName::Templates, index, credit, |contents| {
            contents.templates = Arc::clone(&shelf);
        });
        if let Some(why) = &shelf.unreadable {
            let path = self.templates_folder().unwrap_or(Path::new("")).to_owned();
            let why = why.clone();
            self.complain(ShelfName::Templates, NotDone::NotRead { path, why });
        }
    }

    fn unpacked(&self, why: TemplateError, home: &Path, about: ShelfItem) -> NotDone {
        match why {
            TemplateError::Taken => NotDone::Taken(about),
            TemplateError::MovedOn => NotDone::MovedOn {
                version: self.known().version,
                item: about,
            },
            TemplateError::Disk(error) => not_written(home, &error),
            TemplateError::NotPacked(error) => NotDone::NotPacked(error.to_string()),
            TemplateError::WrongFile(why) => NotDone::WrongFile {
                file: home.to_owned(),
                why: WrongFile::Template(why),
            },
        }
    }

    fn look_at_fonts_in(&self, folder: &mut crate::font_shelf::FontFolder, credit: Credit<'_>) {
        let Some(home) = self.fonts_folder() else {
            return self.complain(ShelfName::Fonts, NotDone::Nowhere);
        };
        match folder.look(home, &self.0.fonts) {
            Ok(None) => {}
            Ok(Some(fonts)) => {
                let index = fonts.iter();
                let index = index.map(|own| (named(&own.file), print_of(own.print())));
                let index: Index = index.collect();
                self.accept(ShelfName::Fonts, index, credit, |contents| {
                    contents.fonts = fonts.into();
                });
            }
            Err(error) => self.complain(
                ShelfName::Fonts,
                NotDone::NotRead {
                    path: home.to_owned(),
                    why: error.to_string(),
                },
            ),
        }
    }
}

/// Очередь на папку: другой редактор, служба и мы кладём в неё по одному.
fn turn_in(folder: &Path) -> Result<Option<FileLock>, NotDone> {
    let turn = fs::create_dir_all(folder).and_then(|()| take_turn(&folder.join(FOLDER_LOCK)));
    turn.map_err(|error| not_written(folder, &error))
}

fn find<'a>(shelf: &'a TemplateShelf, name: &str) -> Option<&'a ShelvedTemplate> {
    shelf.all.iter().find(|own| own.place() == name)
}

fn name_of(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// Имя шаблона, который лежит в этом файле.
fn template_at(path: &Path) -> ShelfItem {
    named(place_of(path))
}

/// Имя с номером, которого нет ни у своих эффектов, ни у встроенных.
fn free_id(id: Id, known: &Snapshot) -> Option<Id> {
    /// Место под номер: имя целиком не длиннее предела.
    const ROOM: usize = 5;
    let base = id.as_str();
    let base = &base[..base.len().min(Id::MAX_LENGTH - ROOM)];
    let mut numbered = NAMESAKES.filter_map(|number| Id::new(&format!("{base}-{number}")));
    numbered.find(|id| !is_id_taken(*id, &known.effects))
}

/// Копия файла в папке `into`. Занятое имя получает номер. Файл бывает большим, поэтому в память целиком он не ложится.
fn copy_into(file: &Path, into: &Path) -> Result<PathBuf, NotDone> {
    let _turn = turn_in(into)?;
    let copied = new_draft(into).and_then(|(draft, mut target)| {
        let copied = fs::File::open(file).and_then(|mut own| io::copy(&mut own, &mut target));
        drop(target);
        let settled = copied.and_then(|_| settle_beside(&draft, file, into));
        // После переезда убирать нечего. А не вышел он или черновик остался под прежним именем, причина уже известна.
        let _ = fs::remove_file(&draft);
        settled
    });
    copied.map_err(|error| not_written(into, &error))
}

/// Даёт черновику имя `like` или соседнее с номером: первое, которое свободно в миг переезда.
fn settle_beside(draft: &Path, like: &Path, into: &Path) -> io::Result<PathBuf> {
    let part =
        |part: Option<&std::ffi::OsStr>| part.unwrap_or_default().to_string_lossy().into_owned();
    let (stem, extension) = (part(like.file_stem()), part(like.extension()));
    let numbered = NAMESAKES.map(|number| format!("{stem} {number}.{extension}"));
    for name in std::iter::once(format!("{stem}.{extension}")).chain(numbered) {
        let place = into.join(name);
        match settle(draft, &place) {
            Ok(_) => return Ok(place),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}
