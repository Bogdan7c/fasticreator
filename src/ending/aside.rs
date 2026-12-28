//! Копии работы, которой не нашлось места в своём файле. Лежат в личной папке программы обычными проектами: открыть их можно и без
//! нас, из проводника.
//!
//! О новой копии человеку скажут при следующем запуске. Рядом с ней для этого лежит пустая отметка `.имя.new`: сказали — отметку
//! убирают, а сама копия остаётся человеку.
use super::say;
use crate::{
    model::project::Project,
    personal_home::Home,
    project_file::{
        AtomicProjectWriter, FILE_EXTENSION, Over, ProjectRecord, WriteError, save_over,
    },
    refusal_words::write_error_text,
};
use anyhow::Context as _;
use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    time::SystemTime,
};

const FOLDER: &str = "Unsaved projects";
/// Чем кончается имя отметки.
const MARK: &str = ".new";

#[derive(Debug, Clone)]
pub struct Aside {
    folder: PathBuf,
}

impl Aside {
    /// `None` — личной папки у пользователя нет.
    pub fn usual() -> Option<Self> {
        Home::Own.folder().map(|own| Self::within(&own))
    }

    /// Папка с копиями внутри личной папки `own`.
    pub fn within(own: &Path) -> Self {
        Self {
            folder: own.join(FOLDER),
        }
    }

    /// Кладёт копию под именем проекта. Прежних копий не затирает: занято — рядом встаёт «имя 2».
    pub(super) fn keep(&self, document: &Project, name: &str) -> anyhow::Result<PathBuf> {
        fs::create_dir_all(&self.folder)?;
        let copy = self.free_place(name)?;
        if let Err(error) = self.write(document, &copy) {
            // Пустого файла под именем проекта не оставляют. Главная причина уже есть.
            let _ = fs::remove_file(&copy);
            return Err(error);
        }
        // Копия уже цела. Без отметки о ней не скажут при запуске, но это не повод считать её потерянной.
        if let Err(error) = File::create(mark_of(&copy)) {
            say(format_args!("The copy is not marked as new: {error}"));
        }
        Ok(copy)
    }

    /// Пишет копию поверх прежней, которую сами же и оставили.
    pub(super) fn write(&self, document: &Project, copy: &Path) -> anyhow::Result<()> {
        // Личности у копии нет: она появится, когда копию откроют, и с прежним проектом её не спутают.
        let record = ProjectRecord::of_project(document, None);
        let saved = save_over(record, copy, Over::Anything, &AtomicProjectWriter::new());
        saved
            .map(drop)
            .map_err(|error: WriteError| anyhow::anyhow!(write_error_text(&error)))
    }

    /// Занимает свободное имя. Файл заводят сразу: два окна, которые система закрывает в один миг, выбрали бы одно и то же.
    fn free_place(&self, name: &str) -> anyhow::Result<PathBuf> {
        for number in 1_u32.. {
            let name = match number {
                1 => format!("{name}.{FILE_EXTENSION}"),
                number => format!("{name} {number}.{FILE_EXTENSION}"),
            };
            let place = self.folder.join(name);
            match File::create_new(&place) {
                Ok(_) => return Ok(place),
                Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error.into()),
            }
        }
        None.context("every name is taken")
    }

    /// Копия больше не нужна: вся работа легла в свой файл.
    pub(super) fn forget(copy: &Path) {
        for file in [mark_of(copy), copy.to_owned()] {
            if let Err(error) = fs::remove_file(&file)
                && error.kind() != ErrorKind::NotFound
            {
                say(format_args!(
                    "{} is not needed any more, but it stays: {error}",
                    file.display()
                ));
            }
        }
    }

    /// Копии, о которых человеку ещё не говорили. Самая свежая первая.
    pub fn untold(&self) -> Vec<PathBuf> {
        // Папки нет — и копий нет.
        let Ok(entries) = fs::read_dir(&self.folder) else {
            return Vec::new();
        };
        let marked = entries.filter_map(|entry| {
            let name = entry.ok()?.file_name();
            let name = name.to_str()?.strip_prefix('.')?.strip_suffix(MARK)?;
            Some(self.folder.join(name))
        });
        let mut copies: Vec<(SystemTime, PathBuf)> = marked
            // Копию могли и убрать.
            .filter_map(|copy| Some((fs::metadata(&copy).ok()?.modified().ok()?, copy)))
            .collect();
        copies.sort_unstable_by(|one, other| other.cmp(one));
        copies.into_iter().map(|(_, copy)| copy).collect()
    }

    /// Человек о копии знает.
    pub fn told(copy: &Path) {
        if let Err(error) = fs::remove_file(mark_of(copy)) {
            say(format_args!(
                "{} will be told about again: {error}",
                copy.display()
            ));
        }
    }
}

fn mark_of(copy: &Path) -> PathBuf {
    let mut name = std::ffi::OsString::from(".");
    name.push(copy.file_name().unwrap_or_default());
    name.push(MARK);
    copy.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{project_file::load_document, test_support::TempDir};

    #[test]
    fn copies_do_not_replace_each_other_and_are_told_about_once() {
        let own = TempDir::new("aside");
        let aside = Aside::within(own.path());
        assert!(aside.untold().is_empty(), "папки ещё нет");
        let project = Project::new(Default::default());
        let names = |copies: &[PathBuf]| -> Vec<String> {
            let names = copies.iter().map(|copy| copy.file_name().unwrap());
            names
                .map(|name| name.to_string_lossy().into_owned())
                .collect()
        };
        let first = aside.keep(&project, "Trip").unwrap();
        File::open(&first)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        let second = aside.keep(&project, "Trip").unwrap();
        assert_eq!(load_document(&second).unwrap().document, project);
        assert_eq!(
            names(&aside.untold()),
            ["Trip 2.fcreator", "Trip.fcreator"],
            "свежая первая"
        );
        Aside::told(&second);
        assert_eq!(names(&aside.untold()), ["Trip.fcreator"]);
        assert!(second.exists(), "сама копия остаётся");
        Aside::forget(&first);
        assert!(aside.untold().is_empty() && !first.exists());
    }

    /// Два окна система закрывает в один миг, и у обоих проект без имени.
    #[test]
    fn windows_that_end_at_the_same_moment_keep_their_own_copies() {
        let own = TempDir::new("aside-together");
        let aside = Aside::within(own.path());
        let project = Project::new(Default::default());
        let mut copies: Vec<_> = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..8)
                .map(|_| scope.spawn(|| aside.keep(&project, "Untitled").unwrap()))
                .collect();
            threads
                .into_iter()
                .map(|thread| thread.join().unwrap())
                .collect()
        });
        copies.sort();
        copies.dedup();
        assert_eq!(copies.len(), 8);
        assert_eq!(aside.untold().len(), 8);
    }
}
