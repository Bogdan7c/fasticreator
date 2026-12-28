//! Место готового файла: временный файл рядом с целью и миг, когда он становится настоящим.
//!
//! Экспорт идёт минутами, а стоит в очереди и дольше: за это время место могли занять, а папку — подменить. Поэтому решение
//! «не трогать чужое» принимает не проверка заранее, а сама файловая система в миг публикации, и пишут не по имени папки, а в
//! ту самую папку, которую разрешили.
use crate::error::{EngineError, Result};
use rustix::{
    fd::{AsFd, BorrowedFd, OwnedFd},
    fs::{self, AtFlags, CWD, Mode, OFlags, RenameFlags},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    io,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
};

/// Что делать, если место уже занято.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IfTaken {
    /// Заменить: человек согласился.
    #[default]
    Replace,
    /// Оставить чужой файл как есть и отказать.
    Refuse,
}

/// Папка, в которую разрешили писать, какой она была в миг разрешения: на её месте может оказаться другая.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderMark {
    device: u64,
    inode: u64,
}

impl FolderMark {
    /// `folder` — настоящий путь, без ссылок. Ссылка на его месте — отказ.
    pub fn of(folder: &Path) -> io::Result<Self> {
        let opened = open_folder(folder)?;
        if real_path(&opened)? != folder {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Self::of_opened(&opened)
    }

    fn of_opened(folder: &OwnedFd) -> io::Result<Self> {
        let known = fs::fstat(folder)?;
        Ok(Self {
            device: known.st_dev,
            inode: known.st_ino,
        })
    }
}

/// На каких условиях готовый файл встаёт на своё место. Обычные — как у кнопки в окне: заменить и папку не сверять.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Publishing {
    pub if_taken: IfTaken,
    /// `None` — папку выбрал сам человек, и писать можно по её имени.
    pub folder: Option<FolderMark>,
}

/// Временный файл рядом с целью. Если его не довели до конца, удаляется сам.
pub(crate) struct UnfinishedFile {
    /// Путь, по которому его пишут.
    pub(crate) temporary: PathBuf,
    target: PathBuf,
    if_taken: IfTaken,
    pinned: Option<PinnedFolder>,
}

/// Открытая папка: куда бы ни повело её имя, пишут в неё.
struct PinnedFolder {
    opened: OwnedFd,
    allowed: FolderMark,
    path: PathBuf,
}

/// Куда процесс `process_id` пишет, пока файл `target` не готов. Нужно и тому, кто убирает
/// за упавшим процессом. `None` — в пути нет имени файла.
pub fn unfinished_path(target: &Path, process_id: u32) -> Option<PathBuf> {
    let mut hidden = OsString::from(".");
    hidden.push(target.file_name()?);
    hidden.push(format!(".{process_id}.part"));
    Some(target.with_file_name(hidden))
}

impl UnfinishedFile {
    pub(crate) fn new(target: &Path) -> Result<Self> {
        Self::on(target, &Publishing::default())
    }

    /// Место, которое уже нельзя занять, узнают сразу: писать впустую незачем.
    pub(crate) fn on(target: &Path, terms: &Publishing) -> Result<Self> {
        let hidden = unfinished_path(target, std::process::id())
            .ok_or_else(|| EngineError::InvalidRequest("в пути экспорта нет имени файла".into()))?;
        let pinned = terms
            .folder
            .map(|allowed| PinnedFolder::open(target, allowed));
        let pinned = pinned.transpose()?;
        let unfinished = Self {
            temporary: match &pinned {
                Some(folder) => folder.entry(&hidden),
                None => hidden,
            },
            target: target.to_owned(),
            if_taken: terms.if_taken,
            pinned,
        };
        // Ссылка в никуда — тоже чужая: через неё не пишут.
        if terms.if_taken == IfTaken::Refuse && target.symlink_metadata().is_ok() {
            return Err(unfinished.taken());
        }
        Ok(unfinished)
    }

    pub(crate) fn publish(self) -> Result<()> {
        if let Some(folder) = &self.pinned {
            folder.check()?;
        }
        match self.move_into_place() {
            Ok(()) => Ok(()),
            Err(Errno::EXIST) if self.if_taken == IfTaken::Refuse => Err(self.taken()),
            Err(error) => Err(EngineError::Output {
                path: self.target.clone(),
                reason: io::Error::from(error).to_string(),
            }),
        }
    }

    fn move_into_place(&self) -> rustix::io::Result<()> {
        let (folder, from, to) = match &self.pinned {
            // Имена без папки: папка уже в руках.
            Some(pinned) => (
                pinned.opened.as_fd(),
                name_of(&self.temporary),
                name_of(&self.target),
            ),
            None => (CWD, self.temporary.as_path(), self.target.as_path()),
        };
        match self.if_taken {
            IfTaken::Replace => fs::renameat(folder, from, folder, to),
            IfTaken::Refuse => {
                match fs::renameat_with(folder, from, folder, to, RenameFlags::NOREPLACE) {
                    // Файловая система так не умеет. Жёсткая ссылка занятое место тоже не трогает.
                    Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {
                        link_into_place(folder, from, to)
                    }
                    moved => moved,
                }
            }
        }
    }

    fn taken(&self) -> EngineError {
        EngineError::PlaceTaken(self.target.clone())
    }
}

/// Второе имя того же файла вместо переезда. Прежнее, временное, уберёт [`Drop`].
fn link_into_place(folder: BorrowedFd<'_>, from: &Path, to: &Path) -> rustix::io::Result<()> {
    fs::linkat(folder, from, folder, to, AtFlags::empty())
}

fn name_of(path: &Path) -> &Path {
    path.file_name().map_or(path, Path::new)
}

impl PinnedFolder {
    fn open(target: &Path, allowed: FolderMark) -> Result<Self> {
        let path = target.parent().unwrap_or(target).to_owned();
        let changed = |_| EngineError::FolderChanged(path.clone());
        let opened = open_folder(&path).map_err(changed)?;
        let folder = Self {
            opened,
            allowed,
            path,
        };
        folder.check()?;
        Ok(folder)
    }

    /// Та ли это папка и там ли она, где её разрешили. Путь берут у открытой папки, а не у имени: подменить его нечем.
    fn check(&self) -> Result<()> {
        let is_same = FolderMark::of_opened(&self.opened).is_ok_and(|mark| mark == self.allowed);
        let is_there = real_path(&self.opened).is_ok_and(|path| path == self.path);
        if is_same && is_there {
            return Ok(());
        }
        Err(EngineError::FolderChanged(self.path.clone()))
    }

    /// Путь к файлу этой папки, который не зависит от её имени.
    fn entry(&self, file: &Path) -> PathBuf {
        by_descriptor(&self.opened).join(name_of(file))
    }
}

fn open_folder(folder: &Path) -> io::Result<OwnedFd> {
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(fs::open(folder, flags, Mode::empty())?)
}

/// Ссылка ядра на открытую папку: ведёт в неё, как бы её ни переименовали.
fn by_descriptor(folder: &OwnedFd) -> PathBuf {
    PathBuf::from(format!("/proc/self/fd/{}", folder.as_raw_fd()))
}

fn real_path(folder: &OwnedFd) -> io::Result<PathBuf> {
    std::fs::read_link(by_descriptor(folder))
}

impl Drop for UnfinishedFile {
    fn drop(&mut self) {
        // После успешного переименования файла уже нет; других ошибок здесь не исправить.
        let _ = std::fs::remove_file(&self.temporary);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// Папка проверки. Убирает её каждая проверка сама: упавшая оставляет следы.
    fn folder(name: &str) -> PathBuf {
        let name = format!("fasticreator-place-{name}-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder.canonicalize().unwrap()
    }

    fn written(target: &Path, terms: Publishing) -> Result<UnfinishedFile> {
        let file = UnfinishedFile::on(target, &terms)?;
        std::fs::write(&file.temporary, "новое").unwrap();
        Ok(file)
    }

    fn left_in(folder: &Path) -> Vec<String> {
        let names = std::fs::read_dir(folder).unwrap();
        let names = names.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        let mut names: Vec<String> = names.collect();
        names.sort();
        names
    }

    const CAREFUL: Publishing = Publishing {
        if_taken: IfTaken::Refuse,
        folder: None,
    };

    /// Место заняли, пока писали. Чужой файл цел, а своего обломка не остаётся.
    #[test]
    fn a_file_that_appeared_meanwhile_is_not_replaced() {
        let folder = folder("taken");
        let target = folder.join("film.mp4");
        let pinned = Publishing {
            folder: Some(FolderMark::of(&folder).unwrap()),
            ..CAREFUL
        };
        for terms in [CAREFUL, pinned] {
            let file = written(&target, terms).unwrap();
            std::fs::write(&target, "чужое").unwrap();
            let refused = file.publish().unwrap_err();
            assert_eq!(refused, EngineError::PlaceTaken(target.clone()));
            assert_eq!(std::fs::read_to_string(&target).unwrap(), "чужое");
            // Занято ещё до начала — и писать не начинают. Ссылка в никуда место тоже занимает.
            assert!(written(&target, terms).is_err());
            std::fs::remove_file(&target).unwrap();
            symlink("/nonexistent", &target).unwrap();
            assert!(written(&target, terms).is_err());
            std::fs::remove_file(&target).unwrap();
            written(&target, terms).unwrap().publish().unwrap();
            assert_eq!(left_in(&folder), ["film.mp4"]);
            std::fs::remove_file(&target).unwrap();
        }
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Из двух, кто пишет один и тот же файл, место достаётся первому.
    #[test]
    fn the_second_writer_of_one_name_is_refused() {
        let folder = folder("two");
        let target = folder.join("film.mp4");
        let first = written(&target, CAREFUL).unwrap();
        // Второй пишет из другого процесса: временное имя у него своё.
        let mut second = UnfinishedFile::on(&target, &CAREFUL).unwrap();
        second.temporary = folder.join(".film.mp4.0.part");
        std::fs::write(&second.temporary, "второе").unwrap();
        first.publish().unwrap();
        assert!(matches!(second.publish(), Err(EngineError::PlaceTaken(_))));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "новое");
        assert_eq!(left_in(&folder), ["film.mp4"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Где переезд без замены не поддержан, место занимает жёсткая ссылка: занятое она тоже не трогает.
    #[test]
    fn a_link_takes_the_place_only_when_it_is_free() {
        let folder = folder("link");
        let (from, to) = (folder.join("draft"), folder.join("film.mp4"));
        std::fs::write(&from, "новое").unwrap();
        link_into_place(CWD, &from, &to).unwrap();
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "новое");
        assert_eq!(link_into_place(CWD, &from, &to), Err(Errno::EXIST));
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Человек согласился заменить — файл заменён, как и раньше.
    #[test]
    fn an_agreed_replacement_replaces() {
        let folder = folder("replace");
        let target = folder.join("film.mp4");
        std::fs::write(&target, "прежнее").unwrap();
        let file = written(&target, Publishing::default()).unwrap();
        file.publish().unwrap();
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "новое");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// На месте разрешённой папки оказалась ссылка или другая папка: ни до начала, ни в конце туда не пишут.
    #[test]
    fn a_folder_that_was_swapped_gets_nothing() {
        type Swap = fn(&Path, &Path);
        let swaps: [Swap; 2] = [
            |allowed, elsewhere| symlink(elsewhere, allowed).unwrap(),
            |allowed, _| std::fs::create_dir(allowed).unwrap(),
        ];
        for (number, swap) in swaps.into_iter().enumerate() {
            let root = folder(&format!("swap-{number}"));
            let (allowed, elsewhere) = (root.join("allowed"), root.join("elsewhere"));
            std::fs::create_dir(&allowed).unwrap();
            std::fs::create_dir(&elsewhere).unwrap();
            let terms = Publishing {
                if_taken: IfTaken::Replace,
                folder: Some(FolderMark::of(&allowed).unwrap()),
            };
            let target = allowed.join("film.mp4");
            let begun = written(&target, terms).unwrap();
            let moved = root.join("moved");
            std::fs::rename(&allowed, &moved).unwrap();
            swap(&allowed, &elsewhere);
            let changed = EngineError::FolderChanged(allowed.clone());
            assert_eq!(begun.publish().unwrap_err(), changed);
            assert_eq!(written(&target, terms).err(), Some(changed));
            for folder in [&moved, &elsewhere, &allowed] {
                assert_eq!(left_in(folder), <[String; 0]>::default());
            }
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    /// Весь экспорт, кроме видеоблока: файл пишется в закреплённую папку, а занятое посреди работы место остаётся чужим.
    #[test]
    fn an_export_keeps_to_its_folder_and_leaves_a_foreign_file_alone() {
        use crate::{
            export::{
                Container, ExportErrand, ExportSettings, SoundTrack, VideoCodec,
                stand::export_with_ready_picture,
            },
            test_support::{clip, gpu, range, segment, solid, timeline},
            timeline::{PixelSize, VisualContent, VisualStyle},
        };
        let folder = folder("export");
        let target = folder.join("film.mp4");
        let red = VisualContent::Media(segment(solid("c03030"), 0.0));
        let montage = timeline(vec![vec![clip(1, red, VisualStyle::default())]]);
        let settings = ExportSettings {
            path: target.clone(),
            publishing: Publishing {
                if_taken: IfTaken::Refuse,
                folder: Some(FolderMark::of(&folder).unwrap()),
            },
            range: range(0.0, 0.2),
            size: PixelSize {
                width: 64,
                height: 64,
            },
            frame_rate: montage.frame_rate,
            container: Container::Mp4,
            codec: VideoCodec::Hevc,
            video_bit_rate: 1_000_000,
            sound: SoundTrack::None,
        };
        let run = |after_frame: &mut dyn FnMut()| {
            let mut progress = |_| after_frame();
            let cancel = Default::default();
            let errand = ExportErrand::default();
            export_with_ready_picture(errand, &gpu(), &montage, &settings, &cancel, &mut progress)
        };
        run(&mut || {}).unwrap();
        assert!(target.metadata().unwrap().len() > 0);
        std::fs::remove_file(&target).unwrap();
        let taken = run(&mut || std::fs::write(&target, "чужое").unwrap());
        assert_eq!(taken, Err(EngineError::PlaceTaken(target.clone())));
        assert_eq!(std::fs::read_to_string(&target).unwrap(), "чужое");
        assert_eq!(left_in(&folder), ["film.mp4"]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_link_is_not_a_folder_to_remember() {
        let root = folder("mark");
        let (real, link) = (root.join("real"), root.join("link"));
        std::fs::create_dir(&real).unwrap();
        symlink(&real, &link).unwrap();
        assert!(FolderMark::of(&real).is_ok());
        assert!(FolderMark::of(&link).is_err());
        // Ссылка бывает и посередине пути.
        std::fs::create_dir(real.join("inner")).unwrap();
        assert!(FolderMark::of(&link.join("inner")).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
