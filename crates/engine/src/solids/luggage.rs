//! Файлы посчитанной физики в руках: убрать лишние и забрать с собой, когда проект переехал. Чьи они и пора ли, решает служба, а полка здесь своя.
use super::kept::{KeptShelf, files_in};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read as _},
    path::{Path, PathBuf},
};

/// Столько копируют между двумя вопросами, не пора ли бросить. Не настройка: файл от этого не меняется.
const PORTION: u64 = 64 * 1024 * 1024;

/// Файл, который не удалился.
#[derive(Debug)]
pub struct NotRemoved {
    pub file: PathBuf,
    pub why: io::Error,
}

impl KeptShelf {
    /// Удаляет эти файлы, а с последним — и опустевшую папку. Ответ — сколько их было на самом деле.
    pub fn remove(files: &[PathBuf]) -> Result<usize, NotRemoved> {
        let mut removed = 0;
        for file in files {
            match fs::remove_file(file) {
                Ok(()) => removed += 1,
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(why) => {
                    let file = file.clone();
                    return Err(NotRemoved { file, why });
                }
            }
            Self::forget_folder_of(file);
        }
        Ok(removed)
    }

    /// Убирает папку этого файла, если в ней не осталось ничего. Чужое в ней бывает, и тогда она остаётся.
    pub fn forget_folder_of(file: &Path) {
        if let Some(folder) = file.parent() {
            forget_if_empty(folder);
        }
    }

    /// Убирает опустевшую папку рядом с проектом.
    pub fn forget_empty_place(&self) {
        if let Some(folder) = &self.beside_project {
            forget_if_empty(folder);
        }
    }

    /// Сколько занимает файл. Нет его — ничего.
    pub fn size_of(file: &Path) -> u64 {
        file.metadata().map_or(0, |own| own.len())
    }
}

fn forget_if_empty(folder: &Path) {
    let Err(error) = fs::remove_dir(folder) else {
        return;
    };
    let is_usual = matches!(
        error.kind(),
        io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
    );
    if !is_usual {
        eprintln!("Пустая папка {} осталась: {error}", folder.display());
    }
}

/// Посчитанная физика, которой на новом месте ещё нет.
pub struct Luggage {
    pieces: Vec<LuggagePiece>,
    into: PathBuf,
}

pub struct LuggagePiece {
    file: PathBuf,
    /// Где она должна оказаться.
    pub target: PathBuf,
    bytes: u64,
}

impl Luggage {
    /// Что лежит в одной папке и чего нет в другой. Лежащее там не заменяют.
    pub fn between(from: &Path, into: &Path) -> Self {
        let pieces = files_in(from).into_iter().filter_map(|file| {
            let target = into.join(file.file_name()?);
            let bytes = KeptShelf::size_of(&file);
            Some(LuggagePiece {
                file,
                target,
                bytes,
            })
        });
        Self {
            pieces: pieces.filter(|own| !own.target.exists()).collect(),
            into: into.to_owned(),
        }
    }

    pub fn pieces(&self) -> &[LuggagePiece] {
        &self.pieces
    }

    pub fn bytes(&self) -> u64 {
        self.pieces.iter().map(|own| own.bytes).sum()
    }

    /// Заводит папку, куда всё это ляжет.
    pub fn make_room(&self) -> io::Result<()> {
        fs::create_dir_all(&self.into)
    }
}

impl LuggagePiece {
    /// Копирует файл в черновик порциями. Файловая система, которая умеет, гигабайты при этом не переписывает, а делит. [`Interrupted`](io::ErrorKind::Interrupted) — велели
    /// остановиться.
    pub fn copy_into(
        &self,
        draft: &Path,
        should_stop: &dyn Fn() -> bool,
        did: &mut dyn FnMut(u64),
    ) -> io::Result<()> {
        let from = File::open(&self.file)?;
        let mut into = OpenOptions::new().write(true).open(draft)?;
        loop {
            if should_stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let copied = io::copy(&mut (&from).take(PORTION), &mut into)?;
            if copied == 0 {
                return Ok(());
            }
            did(copied);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    fn put(folder: &TempDir, place: &str) -> PathBuf {
        let path = folder.path().join(place);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, place).unwrap();
        path
    }

    /// Удаляется только своё, а папка — лишь когда опустела.
    #[test]
    fn removing_takes_only_our_files() {
        let folder = TempDir::new("luggage-remove");
        let own = put(&folder, "film Physics/00000000000000aa.physics");
        let foreign = put(&folder, "film Physics/notes.txt");
        let gone = own.with_file_name("00000000000000bb.physics");
        assert_eq!(KeptShelf::remove(&[own.clone(), gone]).unwrap(), 1);
        assert!(!own.exists() && foreign.is_file());
        fs::remove_file(&foreign).unwrap();
        let last = put(&folder, "film Physics/00000000000000cc.physics");
        KeptShelf::remove(&[last]).unwrap();
        assert!(!folder.path().join("film Physics").exists());
    }

    /// Берут с собой только недостающее, и копия та же до байта. Велели бросить — так и отвечают.
    #[test]
    fn only_what_is_missing_is_brought_along() {
        let folder = TempDir::new("luggage-bring");
        let first = put(&folder, "one Physics/00000000000000aa.physics");
        put(&folder, "one Physics/00000000000000bb.physics");
        put(&folder, "one Physics/notes.txt");
        let there = put(&folder, "two Physics/00000000000000bb.physics");
        let luggage = Luggage::between(first.parent().unwrap(), there.parent().unwrap());
        let [piece] = luggage.pieces() else {
            panic!("недостаёт одного");
        };
        assert_eq!(
            piece.target,
            there.with_file_name("00000000000000aa.physics")
        );
        assert_eq!(luggage.bytes(), KeptShelf::size_of(&first));
        let draft = put(&folder, "draft");
        fs::write(&draft, "").unwrap();
        let stopped = piece.copy_into(&draft, &|| true, &mut |_| ()).unwrap_err();
        assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
        let mut copied = 0;
        piece
            .copy_into(&draft, &|| false, &mut |bytes| copied += bytes)
            .unwrap();
        assert_eq!(copied, luggage.bytes());
        assert_eq!(fs::read(&draft).unwrap(), fs::read(&first).unwrap());
    }
}
