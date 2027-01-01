//! Что из физики монтажа лежит файлом рядом с проектом и можно ли на это положиться: слова, которые услышат человек и программа.
use super::{
    health::is_spoiling,
    kept::KeptTape,
    rig::Layout,
    shelf::{KeptShelf, begins_with, clips_of, key_of, name_of, short},
};
use crate::plan::World;
use std::{path::PathBuf, sync::Arc};

/// Что известно о закреплённой физике одного монтажа.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct KeptStanding {
    /// Сколько байтов занимает верный файл и где он.
    pub kept: Option<u64>,
    pub own: Option<PathBuf>,
    /// Падение в нём то самое, а записали его, когда предметы выглядели иначе. Здесь он играет, но на другом компьютере его по нынешнему документу не узнают.
    pub is_for_former_look: bool,
    /// Почему файла с этим падением всё равно что нет.
    pub trouble: Option<KeptTrouble>,
    /// Файлы от других видов тех же предметов: прежних или из соседней ветки. И от прежнего решателя: нынешний ответил бы иначе.
    pub outdated: Vec<PathBuf>,
    /// Папка рядом с прежним файлом проекта, где это падение лежит, а сюда ещё не доехало.
    pub left_at: Option<PathBuf>,
}

/// Что не так с файлом, в котором лежит это самое падение.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeptTrouble {
    /// В нём не то, что туда писали.
    Damaged(CountedOn),
    /// Диск его сейчас не отдаёт. Цел ли он, неизвестно.
    Unreadable,
}

/// Где посчитали то, что лежит в файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountedOn {
    ThisComputer,
    /// Посчитанное здесь немного отличалось бы от него.
    AnotherComputer,
}

impl KeptShelf {
    /// Что закреплено за этим миром. `current` — файл, из которого он играет сейчас, `layout` — его тела. Верный файл читают до конца: «сохранено» обещает, что он цел. `None` — велели остановиться.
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
        let (mut own, mut is_unread) = (None, false);
        for tape in self.candidates(world, (layout, current), &files) {
            match tape.is_whole(should_stop) {
                Ok(true) => {
                    own = Some(tape);
                    break;
                }
                Ok(false) => return None,
                Err(error) => {
                    eprintln!(
                        "Физика из {} не прочиталась: {error}",
                        tape.path().display()
                    );
                    is_unread |= !is_spoiling(&error);
                }
            }
        }
        let trouble = match &own {
            Some(_) => None,
            None if is_unread => Some(KeptTrouble::Unreadable),
            None => self
                .damage(world, (layout, current))
                .map(KeptTrouble::Damaged),
        };
        let clips = clips_of(world);
        let own_path = own.as_ref().map(|tape| tape.path().to_owned());
        let others = files.iter().filter(|path| Some(*path) != own_path.as_ref());
        let outdated = others.filter(|path| {
            let tape = self
                .open(path)
                .ok()
                .filter(|_| !self.health.is_spoiled(path));
            let is_former =
                |tape: &KeptTape| !tape.is_named_for(world) || !tape.is_solved_as_here();
            tape.is_some_and(|tape| is_former(&tape) && tape.is_about_any(&clips))
        });
        Some(KeptStanding {
            outdated: outdated.cloned().collect(),
            kept: own_path
                .as_ref()
                .and_then(|path| Some(path.metadata().ok()?.len())),
            is_for_former_look: own.is_some_and(|tape| !tape.is_named_for(world)),
            own: own_path,
            trouble,
            left_at: None,
        })
    }

    /// Файлы, где это самое падение, похоже, лежит. Записанный по нынешнему документу — первым, а за ним тот, из которого играют: правка цвета меняет отпечаток, но не падение.
    pub(super) fn candidates(
        &self,
        world: &World,
        (layout, current): (&Layout, Option<&Arc<KeptTape>>),
        files: &[PathBuf],
    ) -> Vec<Arc<KeptTape>> {
        let current = current.filter(|tape| {
            let is_here = files.iter().any(|path| path == tape.path());
            is_here && !tape.is_rejected() && !self.health.is_spoiled(tape.path())
        });
        let exact = self.made_for(world, layout, files);
        let is_same = exact.as_ref().zip(current);
        let is_same = is_same.is_some_and(|(exact, current)| exact.path() == current.path());
        let current = current.filter(|_| !is_same).cloned();
        exact.into_iter().chain(current).collect()
    }

    /// Лежит ли рядом испорченный файл, который обещает это самое падение, и чей в нём был расчёт.
    pub(super) fn damage(
        &self,
        world: &World,
        (layout, current): (&Layout, Option<&Arc<KeptTape>>),
    ) -> Option<CountedOn> {
        let key = key_of(world);
        let files = self.files();
        let damaged = files.iter().find(|path| {
            let is_played = current.is_some_and(|tape| tape.path() == *path);
            (is_played || begins_with(path, &short(&key))) && self.is_spoiled(path)
        })?;
        // Описание бывает и цело. А нет — о телах говорит имя.
        let is_ours = match self.open(damaged) {
            Ok(tape) => tape.is_laid_as(layout),
            Err(_) => begins_with(damaged, &name_of(&key, layout)),
        };
        Some(if is_ours {
            CountedOn::ThisComputer
        } else {
            CountedOn::AnotherComputer
        })
    }
}
