//! Папка с физикой рядом с проектом: как называются файлы, какой подойдёт миру и чьи лежат рядом.
//!
//! Имя состоит из двух частей. Первая — отпечаток падения по документу, и по ней файл находят на любом компьютере. Вторая — чем и из чего его посчитали: решатель и собранные тела. Имя поэтому говорит о
//! расчёте всё, и файл под ним не переписывают никогда: другой расчёт ложится рядом под своим.
use super::{films::print_of_pictures, head::Key, health::Health, kept::KeptTape, rig::Layout};
use crate::{
    model::ids::ClipId,
    plan::{Purpose, World},
};
use sha2::{Digest as _, Sha256};
use std::{
    fmt::Write as _,
    fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Расширение файла рядом с проектом.
pub(crate) const EXTENSION: &str = "physics";

/// Где лежит посчитанная физика. Копия помнит о файлах то же самое.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeptShelf {
    /// Папка рядом с проектом. `None` — проект ещё не сохраняли.
    pub beside_project: Option<PathBuf>,
    pub(super) health: Health,
}

/// Что известно о закреплённой физике одного монтажа.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeptStanding {
    /// Сколько байтов занимает верный файл и где он.
    pub kept: Option<u64>,
    pub own: Option<PathBuf>,
    /// Файлы от других видов тех же предметов: прежних или из соседней ветки.
    pub outdated: Vec<PathBuf>,
    /// Папка рядом с прежним файлом проекта, где это падение лежит, а сюда ещё не доехало.
    pub left_at: Option<PathBuf>,
}

/// Отпечаток падения по его словам. Черновик и чистовик различают не здесь: файл всегда чистовой.
pub(super) fn key_of(world: &World) -> Key {
    struct Digesting(Sha256);
    impl std::fmt::Write for Digesting {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            self.0.update(text.as_bytes());
            Ok(())
        }
    }
    let mut mark = Digesting(Sha256::new());
    // Запись в память не бывает неудачной.
    let _ = write!(mark, "{:?}", world.essence());
    mark.0.finalize().into()
}

fn short(bytes: &[u8]) -> String {
    bytes[..8].iter().fold(String::new(), |mut name, byte| {
        let _ = write!(name, "{byte:02x}");
        name
    })
}

/// Имя без расширения.
fn name_of(key: &Key, layout: &Layout) -> String {
    let mut rest = Sha256::new();
    rest.update(physics::SOLVER.to_le_bytes());
    rest.update(layout.print.to_le_bytes());
    format!("{}-{}", short(key), short(&rest.finalize()))
}

/// Первая часть имени: отпечаток падения. В прежних версиях ею имя и кончалось.
pub(super) fn is_first_name(name: &str) -> bool {
    name.len() == 16 && name.bytes().all(|own| own.is_ascii_hexdigit())
}

/// Так называются только файлы с посчитанной физикой.
fn is_name(name: &str) -> bool {
    let (first, rest) = name.split_once('-').unwrap_or((name, ""));
    is_first_name(first) && (rest.is_empty() && !name.contains('-') || is_first_name(rest))
}

pub(super) fn clips_of(world: &World) -> Vec<u64> {
    let mut clips: Vec<u64> = world.takers().map(ClipId::value).collect();
    clips.sort_unstable();
    clips.dedup();
    clips
}

/// Папка для посчитанного рядом с файлом проекта: «Реклама Physics» возле «Реклама.fcreator».
pub fn folder_beside(project: &Path) -> PathBuf {
    let stem = project.file_stem().unwrap_or_default().to_string_lossy();
    project.with_file_name(format!("{stem} Physics"))
}

/// Посчитанная физика в этой папке, чья бы она ни была. Папки нет — пусто. Не прочиталась — это беда, и за пустую её не выдают.
pub(super) fn files_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let is_ours = |path: &PathBuf| {
        let stem = path.file_stem().and_then(|stem| stem.to_str());
        stem.is_some_and(is_name) && path.extension().is_some_and(|own| own == EXTENSION)
    };
    let files = entries.map(|entry| Ok(entry?.path()));
    let mut files = files.collect::<io::Result<Vec<_>>>()?;
    files.retain(is_ours);
    files.sort();
    Ok(files)
}

impl KeptShelf {
    pub fn beside(folder: Option<PathBuf>) -> Self {
        Self {
            beside_project: folder,
            health: Health::default(),
        }
    }

    /// Та же полка, но проект живёт рядом с этой папкой. Что о файлах известно, она помнит.
    #[must_use]
    pub fn moved_to(&self, folder: PathBuf) -> Self {
        Self {
            beside_project: Some(folder),
            health: self.health.clone(),
        }
    }

    /// Лежит ли на этом месте испорченный файл. Имя обещает это самое падение, так что нужен он не был никому, а новому мешает.
    pub fn is_taken_by_spoiled(&self, path: &Path) -> bool {
        path.exists() && (self.health.is_spoiled(path) || self.open(path).is_err())
    }

    /// Все файлы. О папке, которую не прочесть, говорят и дальше считают сами: показ из-за неё не встаёт.
    pub(super) fn files(&self) -> Vec<PathBuf> {
        let Some(folder) = &self.beside_project else {
            return Vec::new();
        };
        files_in(folder).unwrap_or_else(|error| {
            eprintln!("Папка {} не прочиталась: {error}", folder.display());
            Vec::new()
        })
    }

    /// Обещает ли имя файла это самое падение.
    pub(super) fn is_named_for(path: &Path, key: &Key) -> bool {
        begins_with(path, &short(key))
    }

    pub(super) fn open(&self, path: &Path) -> io::Result<Arc<KeptTape>> {
        KeptTape::open(path, &self.health)
    }

    /// Куда ложится расчёт с этими телами. `None` — класть некуда.
    pub(super) fn path(&self, key: &Key, layout: &Layout) -> Option<PathBuf> {
        let folder = self.beside_project.as_ref()?;
        let name = name_of(key, layout);
        Some(folder.join(name).with_extension(EXTENSION))
    }

    /// Если рядом, похоже, лежит готовое, мир становится чистовым: закрепляют только чистовик. Подойдёт ли оно, узнают, когда соберут тела.
    pub(super) fn dress(&self, world: &mut World) {
        let files = self.files();
        if files.is_empty() {
            return;
        }
        let first = short(&key_of(world));
        let pictures = print_of_pictures(world);
        let mut own = files.iter().filter(|path| begins_with(path, &first));
        if own.any(|path| self.health.may_suit(path, pictures)) {
            world.purpose = Purpose::Final;
        }
    }

    /// Файл, где эти самые тела уже посчитаны. Сначала смотрят на то, что сделано по этому же документу, потом на остальное: правка, которая расчёта не касается, цвета или имени, не повод считать
    /// заново. `print_of` — отпечатки шагов нового мира.
    pub(super) fn find(
        &self,
        world: &World,
        layout: &Layout,
        print_of: impl Fn(usize) -> u64,
    ) -> Option<Arc<KeptTape>> {
        let files = self.files();
        if files.is_empty() {
            return None;
        }
        let kept = self.made_for(world, layout, &files);
        kept.or_else(|| self.with_same_steps(layout, print_of, &files))
    }

    /// То, что сделано по этому же документу.
    pub(super) fn made_for(
        &self,
        world: &World,
        layout: &Layout,
        files: &[PathBuf],
    ) -> Option<Arc<KeptTape>> {
        let key = key_of(world);
        let (first, whole) = (short(&key), name_of(&key, layout));
        let pictures = print_of_pictures(world);
        let own = files.iter().filter(|path| begins_with(path, &first));
        let mut own: Vec<_> = own
            .filter(|path| self.health.may_suit(path, pictures))
            .collect();
        // Точное совпадение — первым.
        own.sort_by_key(|path| !begins_with(path, &whole));
        own.into_iter().find_map(|path| {
            let tape = self.tried(path)?;
            if tape.is_of(&key, world, layout) {
                return Some(tape);
            }
            self.health.is_about_others(path, pictures);
            None
        })
    }

    /// Файл с теми же телами и теми же шагами.
    fn with_same_steps(
        &self,
        layout: &Layout,
        print_of: impl Fn(usize) -> u64,
        files: &[PathBuf],
    ) -> Option<Arc<KeptTape>> {
        let tapes = files.iter().filter_map(|path| self.tried(path));
        let mut tapes = tapes.filter(|tape| tape.fits(layout) && tape.is_laid_as(layout));
        tapes.find(|tape| {
            let mut steps = tape.steps().iter().enumerate();
            steps.all(|(number, step)| step.print == print_of(number))
        })
    }

    /// Открывает файл, если ему ещё верят. Испорченный — не беда: посчитаем сами. Но молчать о нём нельзя.
    fn tried(&self, path: &Path) -> Option<Arc<KeptTape>> {
        if self.health.is_spoiled(path) {
            return None;
        }
        self.open(path)
            .inspect_err(|error| {
                eprintln!("Физика из {} не годится: {error}", path.display());
                if error.kind() == io::ErrorKind::InvalidData {
                    self.health.is_spoiled_now(path);
                }
            })
            .ok()
    }

    /// Что закреплено за этим миром. `current` — файл, из которого он играет сейчас, `layout` — его тела, если их уже собрали. Верный файл читают до конца: «сохранено» обещает, что он цел.
    /// `None` — велели остановиться.
    pub(super) fn standing(
        &self,
        world: &World,
        (layout, current): (&Layout, Option<&Arc<KeptTape>>),
        should_stop: &dyn Fn() -> bool,
    ) -> Option<KeptStanding> {
        let files = self.files();
        if files.is_empty() {
            return Some(KeptStanding::default());
        }
        let is_there = |tape: &&Arc<KeptTape>| files.iter().any(|path| path == tape.path());
        let current = current.filter(is_there).cloned();
        let own = current.or_else(|| self.made_for(world, layout, &files));
        let own = match own {
            Some(tape) => match tape.is_whole(should_stop) {
                Ok(true) => Some(tape),
                Ok(false) => return None,
                Err(error) => {
                    eprintln!("Физика из {} испорчена: {error}", tape.path().display());
                    None
                }
            },
            None => None,
        };
        let clips = clips_of(world);
        let own = own.map(|tape| tape.path().to_owned());
        let others = files.iter().filter(|path| Some(*path) != own.as_ref());
        let outdated = others.filter(|path| {
            let tape = self.open(path);
            tape.is_ok_and(|tape| tape.is_about_any(&clips))
        });
        Some(KeptStanding {
            outdated: outdated.cloned().collect(),
            kept: own
                .as_ref()
                .and_then(|path| Some(path.metadata().ok()?.len())),
            own,
            left_at: None,
        })
    }
}

fn begins_with(path: &Path, name: &str) -> bool {
    let own = path.file_stem().and_then(|own| own.to_str());
    own.is_some_and(|own| own.starts_with(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Имена прежних версий и нынешние — наши, а всё остальное в папке — чужое.
    #[test]
    fn only_our_names_are_ours() {
        for name in ["00000000000000aa", "00000000000000aa-ffffffffffffffff"] {
            assert!(is_name(name), "{name}");
        }
        for name in [
            "notes",
            "00000000000000aa-",
            "00000000000000aa-part",
            "00000000000000aa-ffffffffffffffff-1",
            "00000000000000a",
        ] {
            assert!(!is_name(name), "{name}");
        }
    }
}
