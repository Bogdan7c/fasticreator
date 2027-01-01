//! Папки записей: имена дублей, место готового и место спасённого.
//!
//! Пока человек говорит, файл носит рабочее имя: «Voice 3 (unfinished).wav» рядом с будущим «Voice 3.wav». По нему незаконченную запись узнаёт и человек, и следующий запуск.
use super::draft::{Disk, Draft, confirm_name};
use crate::error::{EngineError, Result};
use free_place::FileIdentity;
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

const NAME: &str = "Voice";
const EXTENSION: &str = "wav";
const UNFINISHED: &str = "(unfinished)";
/// Столько соседних имён пробуют, прежде чем признать, что с папкой что-то не так. Не настройка: человеку такого не выбирать.
const NAMES_TRIED: u32 = 1000;

/// Куда писать.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeFolders {
    /// Папка записей проекта.
    pub usual: PathBuf,
    /// Куда складывать, когда в неё не выходит: диск отказал, папку убрали или файл подменили. `None` — больше некуда.
    pub rescued: Option<PathBuf>,
}

/// Файл на своём месте.
#[derive(Debug)]
pub(super) struct Placed {
    pub path: PathBuf,
    pub identity: Option<FileIdentity>,
    pub is_rescued: bool,
    /// Сколько отсчётов в нём на самом деле.
    pub samples: u64,
}

pub(super) struct Shelf {
    folders: TakeFolders,
    disk: Arc<dyn Disk>,
}

impl Shelf {
    pub(super) const fn new(folders: TakeFolders, disk: Arc<dyn Disk>) -> Self {
        Self { folders, disk }
    }

    /// Все папки по порядку: сперва своя, потом запасная.
    pub(super) fn folders(&self) -> Vec<PathBuf> {
        let usual = std::iter::once(self.folders.usual.clone());
        usual.chain(self.folders.rescued.clone()).collect()
    }

    /// Рабочий файл в этой папке. Папку заводят. Занял имя кто-то другой в этот самый миг — берут следующее.
    pub(super) fn begin_in(&self, folder: &Path) -> Result<Draft> {
        let refused = |error: io::Error| EngineError::Output {
            path: folder.to_owned(),
            reason: error.to_string(),
        };
        let first = first_free_number(folder).map_err(refused)?;
        for number in first..first.saturating_add(NAMES_TRIED) {
            match Draft::create(&self.disk, folder.join(working_name(number))) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(refused(error)),
                Ok(draft) => return Ok(draft),
            }
        }
        Err(refused(io::ErrorKind::AlreadyExists.into()))
    }

    /// Даёт готовому файлу постоянное имя. Под рабочим именем уже не он, папки нет или имя сменить не вышло — всё сказанное переписывают в папку спасённого. Не вышло и там —
    /// файл остаётся под рабочим именем, если он всё ещё под ним, а нет — остаётся то, что успели переписать.
    pub(super) fn settle(&self, draft: &mut Draft) -> Result<Placed> {
        let own = draft.path().to_owned();
        if draft.is_whole()
            && draft.is_at(&own)
            && let Ok(path) = give_name(&own)
            && draft.is_at(&path)
        {
            return Ok(self.placed(path, draft));
        }
        let mut why = None;
        let mut best: Option<Draft> = None;
        // Спасённое кладут отдельно, чтобы его не искали среди обычного. Своя папка — последняя надежда.
        for folder in self.folders().into_iter().rev() {
            let copied = self.begin_in(&folder).and_then(|mut copy| {
                let copied = draft.copy_into(&mut copy);
                if copied.is_ok()
                    || best
                        .as_ref()
                        .is_none_or(|own| own.confirmed() < copy.confirmed())
                {
                    best = Some(copy);
                }
                copied
            });
            match copied {
                Ok(()) => break,
                Err(error) => why = why.or(Some(error)),
            }
        }
        let is_copied = best
            .as_ref()
            .is_some_and(|copy| copy.confirmed() == draft.confirmed());
        if !is_copied && draft.is_whole() && draft.is_at(&own) {
            return Ok(self.placed(own, draft));
        }
        let copied =
            best.and_then(|mut copy| (copy.is_whole() && copy.confirmed() > 0).then_some(copy));
        let Some(copy) = copied else {
            return Err(why.unwrap_or_else(|| draft.failure("the file is gone")));
        };
        let working = copy.path().to_owned();
        let path = give_name(&working).unwrap_or(working);
        Ok(self.placed(path, &copy))
    }

    fn placed(&self, path: PathBuf, draft: &Draft) -> Placed {
        let rescued = self.folders.rescued.as_deref();
        Placed {
            is_rescued: rescued.is_some() && path.parent() == rescued,
            path,
            identity: draft.identity(),
            samples: draft.confirmed(),
        }
    }
}

/// Меняет рабочее имя на постоянное. Занятого не трогает: номер берут следующий.
pub(super) fn give_name(working: &Path) -> io::Result<PathBuf> {
    let folder = working.parent().unwrap_or(Path::new(""));
    let first = number_of(working).unwrap_or(1);
    for number in first..first.saturating_add(NAMES_TRIED) {
        let place = folder.join(format!("{NAME} {number}.{EXTENSION}"));
        match free_place::settle(working, &place) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
            Ok(settled) => {
                if let Some(error) = settled.draft_stays {
                    eprintln!("Рабочее имя записи осталось: {error}");
                }
                confirm_name(&place);
                return Ok(place);
            }
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn working_name(number: u32) -> String {
    format!("{NAME} {number} {UNFINISHED}.{EXTENSION}")
}

/// Рабочее ли это имя.
pub(super) fn is_working(path: &Path) -> bool {
    let is_sound = path.extension().is_some_and(|end| end == EXTENSION);
    let stem = path.file_stem().and_then(|stem| stem.to_str());
    is_sound && number_of(path).is_some() && stem.is_some_and(|stem| stem.ends_with(UNFINISHED))
}

fn number_of(path: &Path) -> Option<u32> {
    let stem = path.file_stem()?.to_str()?.strip_prefix(NAME)?;
    let stem = stem.strip_suffix(UNFINISHED).unwrap_or(stem);
    stem.trim().parse().ok()
}

/// «Voice 1», «Voice 2» и так далее. Номера удалённых записей не повторяются, пока жива хотя бы одна более новая.
fn first_free_number(folder: &Path) -> io::Result<u32> {
    std::fs::create_dir_all(folder)?;
    let mut latest = 0;
    for entry in std::fs::read_dir(folder)? {
        latest = latest.max(number_of(Path::new(&entry?.file_name())).unwrap_or(0));
    }
    Ok(latest.saturating_add(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recording::{draft::RealDisk, tests::scratch};

    fn shelf(folder: &Path) -> Shelf {
        let folders = TakeFolders {
            usual: folder.join("usual"),
            rescued: Some(folder.join("rescued")),
        };
        Shelf::new(folders, Arc::new(RealDisk))
    }

    fn spoken(shelf: &Shelf, samples: &[f32]) -> Draft {
        let mut draft = shelf.begin_in(&shelf.folders.usual).unwrap();
        draft.begin(1000).unwrap();
        draft.append(samples).unwrap();
        draft.finish().unwrap();
        draft
    }

    fn sound_in(path: &Path) -> Vec<u8> {
        std::fs::read(path).unwrap()[56..].to_vec()
    }

    #[test]
    fn takes_are_numbered_and_never_cover_each_other() {
        let folder = scratch("shelf-names");
        let shelf = shelf(&folder);
        let usual = shelf.folders.usual.clone();
        let mut first = spoken(&shelf, &[0.1; 4]);
        assert_eq!(first.path(), usual.join("Voice 1 (unfinished).wav"));
        assert!(is_working(first.path()));
        // Второе окно пишет в ту же папку в то же время.
        let mut second = spoken(&shelf, &[0.2; 4]);
        assert_eq!(second.path(), usual.join("Voice 2 (unfinished).wav"));
        // Имя, на которое рассчитывал первый, занял кто-то ещё.
        std::fs::write(usual.join("Voice 1.wav"), b"someone").unwrap();
        let first = shelf.settle(&mut first).unwrap();
        assert_eq!(first.path, usual.join("Voice 2.wav"));
        assert!(!first.is_rescued && !is_working(&first.path));
        assert_eq!(
            shelf.settle(&mut second).unwrap().path,
            usual.join("Voice 3.wav")
        );
        assert_eq!(
            std::fs::read(usual.join("Voice 1.wav")).unwrap(),
            b"someone"
        );
        for name in ["Voice 7.wav", "Voice of a friend.wav"] {
            std::fs::write(usual.join(name), b"").unwrap();
        }
        let next = shelf.begin_in(&usual).unwrap();
        assert_eq!(next.path(), usual.join("Voice 8 (unfinished).wav"));
        assert!(shelf.begin_in(Path::new("/proc/nowhere")).is_err());
    }

    /// Файл подменили, убрали или увезли вместе с папкой, пока он ещё дописывался. Сказанное лежит в открытом файле, оттуда его и берут, а чужого не трогают.
    #[test]
    fn a_take_whose_name_is_lost_is_rescued_from_the_open_file() {
        type Harm = fn(&Path);
        let harms: [(&str, Harm); 3] = [
            ("подменили", |path| {
                std::fs::remove_file(path).unwrap();
                std::fs::write(path, b"someone").unwrap();
            }),
            ("убрали", |path| std::fs::remove_file(path).unwrap()),
            ("папки нет", |path| {
                std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
            }),
        ];
        for (what, harm) in harms {
            let folder = scratch("shelf-rescue");
            let shelf = shelf(&folder);
            let mut draft = spoken(&shelf, &[0.25; 9]);
            let working = draft.path().to_owned();
            harm(&working);
            let placed = shelf.settle(&mut draft).unwrap();
            assert!(placed.is_rescued, "{what}");
            assert_eq!(
                placed.path,
                folder.join("rescued").join("Voice 1.wav"),
                "{what}"
            );
            assert_eq!(
                sound_in(&placed.path),
                [0.25f32.to_le_bytes(); 9].concat(),
                "{what}"
            );
            if working.exists() {
                assert_eq!(std::fs::read(&working).unwrap(), b"someone");
            }
            std::fs::remove_dir_all(folder).unwrap();
        }
    }
}
