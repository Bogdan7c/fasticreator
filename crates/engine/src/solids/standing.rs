//! Что из физики монтажа лежит файлом рядом с проектом и можно ли на это положиться: слова, которые услышат человек и программа.
use super::{
    head::Key,
    health::{is_replaced, is_spoiling},
    kept::KeptTape,
    rig::Layout,
    shelf::{KeptShelf, begins_with, clips_of, key_of, name_of, short},
};
use crate::plan::World;
use std::{io, path::PathBuf, sync::Arc};

/// Столько раз выбирают файл заново, если под рукой его заменили. Не настройка: три замены подряд за одну проверку — это уже диск, на ответы которого не положиться.
pub const TRIES: usize = 3;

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
    /// Не прочиталась сама папка, и есть ли в ней что-нибудь, неизвестно.
    FolderUnreadable,
}

/// Где посчитали то, что лежит в файле.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CountedOn {
    ThisComputer,
    /// Посчитанное здесь немного отличалось бы от него.
    AnotherComputer,
}

impl KeptStanding {
    /// Кроме беды, сказать нечего.
    fn only(trouble: KeptTrouble) -> Self {
        Self {
            trouble: Some(trouble),
            ..Self::default()
        }
    }
}

/// Чем кончился просмотр файлов.
enum Seen {
    /// Целый файл с этим падением.
    Whole(Arc<KeptTape>),
    /// Такого нет.
    Nothing,
    /// Кого-то из похожих прочесть не дали, и ручаться нельзя.
    Unread,
    /// Пока читали, файл под рукой заменили или унесли.
    Replaced,
    Stopped,
}

impl KeptShelf {
    /// Что закреплено за этим миром. `current` — файл, из которого он играет сейчас, `layout` — его тела. Верный файл читают до конца: «сохранено» обещает, что он цел. `None` — велели остановиться.
    pub(super) fn standing(
        &self,
        world: &World,
        (layout, current): (&Layout, Option<&Arc<KeptTape>>),
        should_stop: &dyn Fn() -> bool,
    ) -> Option<KeptStanding> {
        for _ in 0..TRIES {
            let files = match self.files() {
                Ok(files) => files,
                Err(error) => {
                    eprintln!("Папка с физикой не прочиталась: {error}");
                    return Some(KeptStanding::only(KeptTrouble::FolderUnreadable));
                }
            };
            let played = (layout, current);
            let (own, trouble) = match self.look_through(world, played, &files, should_stop) {
                Seen::Whole(own) => (Some(own), None),
                Seen::Nothing => {
                    let damage = self.damage(world, played, &files);
                    (None, damage.map(KeptTrouble::Damaged))
                }
                Seen::Unread => (None, Some(KeptTrouble::Unreadable)),
                Seen::Replaced => continue,
                Seen::Stopped => return None,
            };
            return Some(KeptStanding {
                trouble,
                ..self.about(world, layout, own, &files)
            });
        }
        Some(KeptStanding::only(KeptTrouble::Unreadable))
    }

    /// Читает до конца всё, что похоже на это падение, пока не найдётся целое.
    fn look_through(
        &self,
        world: &World,
        played: (&Layout, Option<&Arc<KeptTape>>),
        files: &[PathBuf],
        should_stop: &dyn Fn() -> bool,
    ) -> Seen {
        let mut is_unread = false;
        for tape in self.candidates(world, played, files) {
            match tape.is_whole(should_stop) {
                Ok(true) => return Seen::Whole(tape),
                Ok(false) => return Seen::Stopped,
                // Пока читали, его унесли или положили другой: он, возможно, и есть нужный.
                Err(error) if is_replaced(&error) || error.kind() == io::ErrorKind::NotFound => {
                    return Seen::Replaced;
                }
                Err(error) => {
                    let place = tape.path().display();
                    eprintln!("Физика из {place} не прочиталась: {error}");
                    is_unread |= !is_spoiling(&error);
                }
            }
        }
        // И тот, которого даже не открыть: есть ли в нём нужное, неизвестно.
        is_unread |= self.unread_for(&key_of(world), files).is_some();
        if is_unread {
            Seen::Unread
        } else {
            Seen::Nothing
        }
    }

    /// Почему не открыть файл, имя которого обещает это падение. Испорченные и пропавшие не в счёт: о них известно всё.
    pub(super) fn unread_for(&self, key: &Key, files: &[PathBuf]) -> Option<io::Error> {
        let own = files.iter().filter(|path| Self::is_named_for(path, key));
        let mut troubles = own.filter_map(|path| self.open(path).err());
        troubles.find(|error| {
            !is_spoiling(error) && !is_replaced(error) && error.kind() != io::ErrorKind::NotFound
        })
    }

    /// Что сказать о целом файле и об остальных.
    fn about(
        &self,
        world: &World,
        layout: &Layout,
        own: Option<Arc<KeptTape>>,
        files: &[PathBuf],
    ) -> KeptStanding {
        let (key, clips) = (key_of(world), clips_of(world));
        let own_path = own.as_ref().map(|tape| tape.path().to_owned());
        let others = files.iter().filter(|path| Some(*path) != own_path.as_ref());
        let outdated = others.filter(|path| {
            let tape = self.open(path).ok().filter(|tape| !tape.is_rejected());
            // «Устарел» — это ответ «не годится» на тот же самый вопрос: спроси об этом иначе, и непригодный файл не назовут никак.
            tape.is_some_and(|tape| !tape.is_of(&key, layout) && tape.is_about_any(&clips))
        });
        KeptStanding {
            outdated: outdated.cloned().collect(),
            kept: own.as_ref().map(|tape| tape.look().bytes()),
            is_for_former_look: own.is_some_and(|tape| !tape.is_named_for(world)),
            own: own_path,
            ..KeptStanding::default()
        }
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
        files: &[PathBuf],
    ) -> Option<CountedOn> {
        let key = key_of(world);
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
