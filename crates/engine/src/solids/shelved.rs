//! Физика монтажа, какой её знает диск. Ни видеокарты, ни самого расчёта здесь нет: по монтажу видно и отпечаток падения, и чьи файлы лежат рядом.
use super::abandoned::sweep;
use super::kept::{KeepPlace, KeptShelf, KeptStanding, KeptTape, Key, clips_of, files_in, key_of};
use crate::{
    model::{ids::MediaId, knowledge::Knowledge, media::MediaSource, project::Project},
    plan::{PlaybackPlan, World},
};
use std::{
    collections::BTreeSet,
    fs, io,
    path::{Path, PathBuf},
};

/// Физика открытого монтажа.
pub struct MontagePhysics {
    world: World,
    key: Key,
}

impl MontagePhysics {
    /// `None` — здесь никто не падает.
    pub fn of(project: &Project, knowledge: &Knowledge) -> Option<Self> {
        let world = PlaybackPlan::world_of(project, knowledge)?;
        Some(Self {
            key: key_of(&world),
            world,
        })
    }

    /// Отпечаток всех, кто в падении участвует, и всего, что на них действует. Правка, которая их не касается, его не меняет.
    pub fn print(&self) -> u64 {
        let mut first = [0; 8];
        first.copy_from_slice(&self.key[..8]);
        u64::from_le_bytes(first)
    }

    /// Файлы библиотеки, по картинке которых узнают форму предметов. `project` — тот самый монтаж.
    pub fn sources<'a>(&self, project: &'a Project) -> impl Iterator<Item = &'a MediaSource> {
        let bare = self
            .world
            .members
            .iter()
            .filter_map(|own| own.bare.as_ref());
        let seen: BTreeSet<MediaId> = bare
            .flat_map(|bare| bare.plan.sources())
            .map(|source| source.resolved().media())
            .collect();
        let all = project.media_sources().iter();
        all.filter(move |source| seen.contains(&source.id()))
    }

    /// Куда на этой полке лёг бы её файл.
    pub fn place_on(&self, shelf: &KeptShelf, place: KeepPlace) -> Option<PathBuf> {
        shelf.path(place, &self.key)
    }

    /// Что от неё лежит на этой полке.
    pub fn standing(&self, shelf: &KeptShelf) -> KeptStanding {
        shelf.standing(&self.world, None)
    }

    /// Все файлы рядом с проектом, которые сделаны для этого монтажа: и верный, и устаревшие, и испорченный под тем же именем.
    pub fn files_beside(&self, shelf: &KeptShelf) -> Vec<PathBuf> {
        let clips = clips_of(&self.world);
        let own = shelf.path(KeepPlace::Project, &self.key);
        let folder = shelf.beside_project.iter();
        let files = folder.flat_map(|folder| files_in(folder));
        let is_ours = |path: &PathBuf| {
            Some(path) == own.as_ref()
                || KeptTape::open(path).is_ok_and(|tape| tape.is_about_any(&clips))
        };
        files.filter(is_ours).collect()
    }
}

impl KeptShelf {
    fn folder(&self, place: KeepPlace) -> Option<&Path> {
        match place {
            KeepPlace::Cache => self.cache.as_deref(),
            KeepPlace::Project => self.beside_project.as_deref(),
        }
    }

    /// Заводит папку, куда ляжет файл.
    pub fn make_room(&self, place: KeepPlace) -> io::Result<()> {
        self.folder(place).map_or(Ok(()), fs::create_dir_all)
    }

    /// Убирает брошенное прежними версиями: их закрывали посреди записи. Чужого и того, что ещё пишут, не трогает. Ответ — сколько файлов убрали.
    pub fn sweep(&self, place: KeepPlace) -> usize {
        self.folder(place).map_or(0, sweep)
    }

    /// Посчитанная физика в этой папке, чья бы она ни была. Чужие файлы в ней не названы.
    pub fn files_in(folder: &Path) -> Vec<PathBuf> {
        files_in(folder)
    }
}
