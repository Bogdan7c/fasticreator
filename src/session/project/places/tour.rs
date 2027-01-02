//! Обход всех мест, где могут лежать копии. Каждое смотрит свой поток: зависшее не держит остальных.
//!
//! О папках проектов, рядом с которыми копии оставили, знают только сами личные места. Поэтому обход растёт на ходу: прочли список — добавили папки из него.
use super::{
    FILE_EXTENSION, Kind, Place, SafePlaces, UNSAVED, folders::folders_in, old_note::NOTE,
};
use crate::{session::project::names::is_project_name, terminal::say};
use document::disk;
use std::{
    collections::BTreeSet,
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

struct Tour<Arrives, Looks> {
    places: SafePlaces,
    /// Папки, куда уже послали: в один и тот же список они попадают и дважды.
    known: Mutex<BTreeSet<PathBuf>>,
    arrives: Arrives,
    looks: Looks,
}

impl SafePlaces {
    /// Посылает смотреть каждое место: личные, папки недавних проектов и файлов `beside`, папки из списка. `arrives` зовут, когда место только нашли, а его ответ
    /// получает `looks` уже в потоке этого места.
    pub(super) fn tour<Ticket: Send + 'static>(
        &self,
        beside: &[PathBuf],
        arrives: impl Fn(&Place) -> Ticket + Send + Sync + 'static,
        looks: impl Fn(&Place, Ticket) + Send + Sync + 'static,
    ) {
        let first = self.to_search(beside);
        let known = first.iter().map(|place| place.folder.clone()).collect();
        let tour = Arc::new(Tour {
            places: self.clone(),
            known: Mutex::new(known),
            arrives,
            looks,
        });
        // Объявляют сразу все: первое могло бы ответить раньше, чем дошли до второго, и показаться последним.
        let first: Vec<_> = first
            .into_iter()
            .map(|place| ((tour.arrives)(&place), place))
            .collect();
        for (ticket, place) in first {
            tour.send(place, ticket);
        }
    }
}

impl<Arrives, Looks> Tour<Arrives, Looks> {
    fn send<Ticket>(self: &Arc<Self>, place: Place, ticket: Ticket)
    where
        Ticket: Send + 'static,
        Arrives: Fn(&Place) -> Ticket + Send + Sync + 'static,
        Looks: Fn(&Place, Ticket) + Send + Sync + 'static,
    {
        let tour = self.clone();
        #[cfg(test)]
        let busy = self.places.tidying.begin();
        let looking = std::thread::Builder::new()
            .name("copies-search".to_owned())
            .spawn(move || {
                #[cfg(test)]
                let _busy = busy;
                if place.kind != Kind::BesideProject && place.is_trusted().unwrap_or(false) {
                    for (_, folder) in folders_in(&place.folder).known {
                        if tour.is_new(&folder) {
                            let place = tour.places.beside(&folder);
                            let ticket = (tour.arrives)(&place);
                            tour.send(place, ticket);
                        }
                    }
                }
                (tour.looks)(&place, ticket);
            });
        if let Err(error) = looking {
            say(format_args!("Copies were not looked for: {error}"));
        }
    }

    fn is_new(&self, folder: &Path) -> bool {
        let mut known = self.known.lock().unwrap_or_else(PoisonError::into_inner);
        known.insert(folder.to_owned())
    }
}

impl Place {
    /// Имена всего, что здесь лежит. Чужой папке не верят. Не прочлась хоть одна строка — не прочлась вся папка: чего в ней не хватает, не узнать.
    pub(super) fn names(&self) -> io::Result<BTreeSet<String>> {
        if !self.is_trusted()? {
            return Ok(BTreeSet::new());
        }
        let mut names = BTreeSet::new();
        for entry in disk::read_dir(&self.folder)? {
            // Имя, которого не записать текстом, дали не мы.
            names.extend(entry?.file_name().into_string().ok());
        }
        Ok(names)
    }

    /// Файлы, которые могли бы быть копиями. В личных местах это все проекты подряд, а рядом с проектом человека — те, что так названы, и те, о которых есть записка от
    /// прежней сборки. Копии ли они, сказано в них самих.
    pub(super) fn copies_among<'a>(
        &'a self,
        names: &'a BTreeSet<String>,
    ) -> impl Iterator<Item = PathBuf> + 'a {
        let noted = names.iter().filter_map(|name| {
            let name = name.strip_prefix('.')?;
            name.strip_suffix(NOTE)
        });
        let is_ours = self.kind != Kind::BesideProject;
        // Так macOS называет служебного соседа файла на чужом диске.
        const BESIDE_ON_MAC: &str = "._";
        let named = names.iter().map(String::as_str).filter(move |name| {
            let is_project = !name.starts_with(BESIDE_ON_MAC) && is_project_name(Path::new(name));
            is_project && (is_ours || is_named_as_copy(name))
        });
        let all: BTreeSet<_> = noted.chain(named).collect();
        all.into_iter().map(|name| self.folder.join(name))
    }
}

/// Так называют копию рядом с проектом: «имя (unsaved copy) 2».
fn is_named_as_copy(name: &str) -> bool {
    let name = name.strip_suffix(FILE_EXTENSION).unwrap_or(name);
    name.contains(UNSAVED)
}
