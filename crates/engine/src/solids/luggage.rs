//! Файлы посчитанной физики в руках: убрать лишние и забрать с собой, когда проект переехал. Чьи они и пора ли, решает служба, а полка здесь своя.
use super::{
    abandoned::{aside_of, settle_aside, sweep},
    health::{Health, is_replaced, is_spoiling},
    kept::KeptTape,
    shelf::{KeptShelf, files_in, folder_beside},
    standing::TRIES,
};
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

    /// Заводит папку, куда ляжет файл.
    pub fn make_room(&self) -> io::Result<()> {
        let folder = self.beside_project.as_deref();
        folder.map_or(Ok(()), fs::create_dir_all)
    }

    /// Убирает брошенное прежними версиями: их закрывали посреди записи. Чужого и того, что ещё пишут, не трогает. Ответ — сколько файлов убрали.
    pub fn sweep(&self) -> usize {
        self.beside_project.as_deref().map_or(0, sweep)
    }

    /// Есть ли папка вообще.
    pub fn has_folder(folder: &Path) -> bool {
        folder.is_dir()
    }

    /// Посчитанная физика в этой папке, чья бы она ни была. Чужие файлы в ней не названы.
    pub fn files_in(folder: &Path) -> io::Result<Vec<PathBuf>> {
        files_in(folder)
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

/// Посчитанная физика, которая должна оказаться на новом месте.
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
    /// Физика проекта, который лежал в файле `project`. Нет ни папки, ни самого файла — диска, скорее всего, просто нет на месте, и сказать «везти нечего» нельзя.
    pub fn of_project(project: &Path, into: &Path) -> io::Result<Self> {
        let from = folder_beside(project);
        if !from.try_exists()? && !project.try_exists()? {
            return Err(io::ErrorKind::NotFound.into());
        }
        Self::between(&from, into)
    }

    /// Что надо привезти из одной папки в другую. Лежит ли оно там уже, узнают, прочитав файл до конца: [`KeptShelf::looks_through`]. Папку не прочесть — это беда: сказать «всё довезли» нельзя.
    pub fn between(from: &Path, into: &Path) -> io::Result<Self> {
        let mut pieces = Vec::new();
        for file in files_in(from)? {
            let bytes = fs::metadata(&file)?.len();
            if let Err(error) = KeptTape::read_head(&file) {
                if error.kind() != io::ErrorKind::InvalidData {
                    return Err(error);
                }
                // Испорченное везти незачем: и на прежнем месте оно не играло.
                eprintln!("{} не везут: {error}", file.display());
                continue;
            }
            let Some(name) = file.file_name() else {
                continue;
            };
            let target = into.join(name);
            pieces.push(LuggagePiece {
                file,
                target,
                bytes,
            });
        }
        Ok(Self {
            pieces,
            into: into.to_owned(),
        })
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

/// Чем кончилось копирование одного файла.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Copied {
    Whole,
    /// Файл испорчен ещё на прежнем месте. Везти его незачем, и остальным он не помеха.
    SpoiledBefore,
}

/// Что лежит на месте, куда везут файл.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum There {
    Nothing,
    /// Прочли до конца, и все суммы сошлись. Под одним именем падение одно, так что это оно и есть.
    Whole,
    /// Внутри не то, что туда писали.
    Spoiled,
    /// Велели остановиться, и чем бы кончилось, неизвестно.
    Stopped,
}

impl KeptShelf {
    /// Читает файл на этом месте до конца. Не прочёлся по другой причине, чем порча, — это беда, и говорить «его нет» нельзя.
    pub fn looks_through(&self, place: &Path, should_stop: &dyn Fn() -> bool) -> io::Result<There> {
        let look = || self.open(place).and_then(|tape| tape.is_whole(should_stop));
        // Заменили, пока читали, — смотрят на новый.
        let mut whole = look();
        for _ in 1..TRIES {
            if !whole.as_ref().is_err_and(is_replaced) {
                break;
            }
            whole = look();
        }
        match whole {
            Ok(true) => Ok(There::Whole),
            Ok(false) => Ok(There::Stopped),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(There::Nothing),
            Err(error) if is_spoiling(&error) => {
                eprintln!("{} испорчен: {error}", place.display());
                Ok(There::Spoiled)
            }
            Err(error) => Err(error),
        }
    }
}

/// Испорченный файл, который уступил место новому. Пока оно живо, он лежит рядом. Дальше решает само место: новый встал — прежний удаляют, не встал — он возвращается.
pub struct Aside {
    place: PathBuf,
    kept_at: PathBuf,
}

impl Aside {
    pub fn of(place: &Path) -> io::Result<Self> {
        let kept_at = aside_of(place);
        fs::rename(place, &kept_at)?;
        Ok(Self {
            place: place.to_owned(),
            kept_at,
        })
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        // Папка всё это время за нами, и занять место было некому.
        if let Err(error) = settle_aside(&self.kept_at, &self.place) {
            eprintln!("{} так и лежит в стороне: {error}", self.kept_at.display());
        }
    }
}

impl LuggagePiece {
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Копирует файл в черновик порциями и сверяет суммы уже на новом месте. Файловая система, которая умеет, гигабайты при этом не переписывает, а делит.
    /// [`Interrupted`](io::ErrorKind::Interrupted) — велели остановиться.
    pub fn copy_into(
        &self,
        draft: &Path,
        should_stop: &dyn Fn() -> bool,
        did: &mut dyn FnMut(u64),
    ) -> io::Result<Copied> {
        let from = File::open(&self.file)?;
        let mut into = OpenOptions::new().write(true).open(draft)?;
        loop {
            if should_stop() {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let copied = io::copy(&mut (&from).take(PORTION), &mut into)?;
            if copied == 0 {
                break;
            }
            did(copied);
        }
        drop(into);
        let is_whole = |file: &Path| {
            let whole = KeptTape::open(file, &Health::default())?.is_whole(should_stop)?;
            whole
                .then_some(())
                .ok_or_else(|| io::Error::from(io::ErrorKind::Interrupted))
        };
        let is_spoiled = |error: &io::Error| error.kind() == io::ErrorKind::InvalidData;
        match is_whole(draft) {
            Ok(()) => Ok(Copied::Whole),
            // Виновата копия или то, с чего её сняли? От этого зависит, пробовать ли снова.
            Err(error) if is_spoiled(&error) => match is_whole(&self.file) {
                Err(before) if is_spoiled(&before) => Ok(Copied::SpoiledBefore),
                Err(before) => Err(before),
                Ok(()) => Err(error),
            },
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{physics::PhysicsRole, project::Project},
        solids::{PaperPhysics, tests::Stage},
        test_support::TempDir,
    };

    fn put(folder: &TempDir, place: &str) -> PathBuf {
        let path = folder.path().join(place);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, place).unwrap();
        path
    }

    /// Монтаж, где падает квадрат с этой высоты: у каждой высоты падение своё.
    fn fall(height: f32) -> Project {
        let mut stage = Stage::new();
        stage.square(PhysicsRole::Solid, [0.0, height]);
        stage.project
    }

    /// Кладёт физику этого падения рядом с проектом.
    fn keep(folder: &Path, height: f32) -> PathBuf {
        let shelf = KeptShelf::beside(Some(folder.to_owned()));
        let physics = PaperPhysics::of(&fall(height), &Default::default()).unwrap();
        shelf.make_room().unwrap();
        let path = physics.place_on(&shelf).unwrap();
        physics.write(&path).unwrap();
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

    /// Копия та же до байта, а испорченное не везут. Что уже лежит на новом месте, узнают, прочитав до конца: и обрывок, и подменённый байт целым не считают.
    #[test]
    fn everything_whole_is_brought_along() {
        let folder = TempDir::new("luggage-bring");
        let [one, two] = ["one Physics", "two Physics"].map(|name| folder.path().join(name));
        let files = [-100.0, -200.0, -300.0].map(|height| keep(&one, height));
        put(&folder, "one Physics/notes.txt");
        put(&folder, "one Physics/00000000000000aa.physics");
        keep(&two, -100.0);
        // Второй файл доехал наполовину: программу закрыли. А у третьего подменён один байт.
        let [whole, torn, spoiled] =
            [0, 1, 2].map(|own: usize| two.join(files[own].file_name().unwrap()));
        fs::write(&torn, &fs::read(&files[1]).unwrap()[..40]).unwrap();
        let mut bytes = fs::read(&files[2]).unwrap();
        bytes[16] ^= 0x40;
        fs::write(&spoiled, bytes).unwrap();
        let luggage = Luggage::between(&one, &two).unwrap();
        let mut left: Vec<_> = luggage.pieces().iter().map(|own| &own.file).collect();
        left.sort();
        let mut expected: Vec<_> = files.iter().collect();
        expected.sort();
        assert_eq!(left, expected);
        let shelf = KeptShelf::beside(Some(two.clone()));
        let there = |path: &Path| shelf.looks_through(path, &|| false).unwrap();
        assert_eq!(
            [there(&whole), there(&torn), there(&spoiled)],
            [There::Whole, There::Spoiled, There::Spoiled]
        );
        assert_eq!(there(&two.join("00000000000000bb.physics")), There::Nothing);
        let folder_instead = two.join("00000000000000cc.physics");
        fs::create_dir(&folder_instead).unwrap();
        assert!(shelf.looks_through(&folder_instead, &|| false).is_err());

        let piece = &luggage.pieces()[0];
        let draft = put(&folder, "draft");
        fs::write(&draft, "").unwrap();
        let stopped = piece.copy_into(&draft, &|| true, &mut |_| ()).unwrap_err();
        assert_eq!(stopped.kind(), io::ErrorKind::Interrupted);
        let mut copied = 0;
        let whole = piece.copy_into(&draft, &|| false, &mut |bytes| copied += bytes);
        assert_eq!(whole.unwrap(), Copied::Whole);
        assert_eq!(copied, KeptShelf::size_of(&piece.file));
        assert_eq!(fs::read(&draft).unwrap(), fs::read(&piece.file).unwrap());

        // Описание цело, а лента испорчена: видно это, только когда её прочли.
        let mut spoiled = fs::read(&piece.file).unwrap();
        spoiled[16] ^= 0x40;
        fs::write(&piece.file, spoiled).unwrap();
        fs::write(&draft, "").unwrap();
        let spoiled = piece.copy_into(&draft, &|| false, &mut |_| ());
        assert_eq!(spoiled.unwrap(), Copied::SpoiledBefore);
    }

    /// Испорченный файл уступает место новому. Новый не встал — прежний на месте, как и был.
    #[test]
    fn a_spoiled_file_goes_only_when_the_new_one_stands() {
        let folder = TempDir::new("luggage-aside");
        let place = put(&folder, "film Physics/00000000000000aa.physics");
        drop(Aside::of(&place).unwrap());
        assert!(place.is_file(), "вернулся");
        let aside = Aside::of(&place).unwrap();
        assert!(!place.exists());
        fs::write(&place, "новый").unwrap();
        drop(aside);
        assert_eq!(fs::read_to_string(&place).unwrap(), "новый");
        assert_eq!(fs::read_dir(place.parent().unwrap()).unwrap().count(), 1);
    }

    /// Нет папки — везти нечего. А папку, которую не прочесть, за пустую не выдают.
    #[test]
    fn an_unreadable_folder_is_a_trouble() {
        let folder = TempDir::new("luggage-unreadable");
        let nowhere = folder.path().join("nowhere");
        let nothing = Luggage::between(&nowhere, folder.path()).unwrap();
        assert!(nothing.pieces().is_empty());
        let file = put(&folder, "a file, not a folder");
        assert!(Luggage::between(&file, folder.path()).is_err());
    }
}
