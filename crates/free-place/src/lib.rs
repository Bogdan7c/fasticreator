//! Готовый файл или папка встаёт на своё место, только если оно свободно в этот самый миг.
//!
//! Проверить место заранее мало: пока файл дописывали, туда могли положить своё облако, другая программа или рука человека, и обычное
//! переименование молча стёрло бы чужое. Поэтому решает не проверка, а сама файловая система, одним движением. Занято — отказ
//! [`AlreadyExists`](io::ErrorKind::AlreadyExists): чужое цело, а готовый черновик лежит под прежним именем.
//!
//! Здесь же — чем файл отличают от другого под тем же именем: [`FileIdentity`].
use std::{io, path::Path};

mod identity;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use identity::FileIdentity;

/// Готовое на своём месте.
#[derive(Debug, Default)]
#[must_use = "черновик мог остаться рядом с готовым"]
pub struct Settled {
    /// Почему прежнее имя убрать не вышло: там осталось то же самое. Бывает только там, где система не умеет переезда без замены и файл на
    /// миг зовут двумя именами. Готового это не портит, поэтому это замечание, а не провал.
    pub draft_stays: Option<io::Error>,
}

/// Даёт черновику `draft` имя `place`. Лежать они обязаны на одной файловой системе, лучше всего — рядом.
pub fn settle(draft: &Path, place: &Path) -> io::Result<Settled> {
    #[cfg(any(test, feature = "test-support"))]
    test_support::meet_the_gap(place);
    #[cfg(unix)]
    return unix::settle(rustix::fs::CWD, draft, place);
    #[cfg(not(unix))]
    elsewhere::settle(draft, place)
}

/// То же внутри папки, которую держат открытой: куда бы ни повело её имя, переезд остаётся в ней самой.
#[cfg(unix)]
pub fn settle_within(
    folder: impl rustix::fd::AsFd,
    draft: &std::ffi::OsStr,
    place: &std::ffi::OsStr,
) -> io::Result<Settled> {
    unix::settle(folder, draft, place)
}

#[cfg(unix)]
mod unix {
    use super::Settled;
    use rustix::{
        fd::AsFd,
        fs::{self, AtFlags, FileType, Mode},
        path::Arg,
    };
    use std::io;

    pub fn settle(folder: impl AsFd, draft: impl Arg, place: impl Arg) -> io::Result<Settled> {
        let folder = folder.as_fd();
        let (draft, place) = (draft.into_c_str()?, place.into_c_str()?);
        #[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
        {
            use rustix::{fs::RenameFlags, io::Errno};
            match fs::renameat_with(folder, &*draft, folder, &*place, RenameFlags::NOREPLACE) {
                // Файловая система так не умеет.
                Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => {}
                moved => {
                    moved?;
                    return Ok(Settled::default());
                }
            }
        }
        step_by_step(folder, &*draft, &*place)
    }

    /// Там, где переезда без замены нет. Место занимает то, что занятого не трогает само: у файла — жёсткая ссылка, у папки — новая
    /// пустая папка, поверх которой переезжает готовая. Успел кто-то положить в пустую своё — переезд откажет, и чужое останется.
    pub fn step_by_step(
        folder: impl AsFd,
        draft: impl Arg,
        place: impl Arg,
    ) -> io::Result<Settled> {
        let folder = folder.as_fd();
        let (draft, place) = (draft.into_c_str()?, place.into_c_str()?);
        // Сразу ссылкой, без вопросов диску до неё: тот, кто зовёт, до последнего мига вправе передумать.
        let Err(no_link) = fs::linkat(folder, &*draft, folder, &*place, AtFlags::empty()) else {
            let removed = fs::unlinkat(folder, &*draft, AtFlags::empty());
            return Ok(Settled {
                draft_stays: removed.err().map(io::Error::from),
            });
        };
        // Папку ссылкой не назвать.
        let known = fs::statat(folder, &*draft, AtFlags::SYMLINK_NOFOLLOW)?;
        if FileType::from_raw_mode(known.st_mode) != FileType::Directory {
            return Err(no_link.into());
        }
        fs::mkdirat(folder, &*place, Mode::RWXU)?;
        fs::renameat(folder, &*draft, folder, &*place).map_err(|error| {
            // Пустую убираем за собой; с чужим внутри она не уберётся.
            let _ = fs::unlinkat(folder, &*place, AtFlags::REMOVEDIR);
            io::Error::from(error)
        })?;
        Ok(Settled::default())
    }
}

#[cfg(not(unix))]
mod elsewhere {
    use super::Settled;
    use std::{fs, io, path::Path};

    /// Файл занимает место жёсткой ссылкой: занятого она не трогает. Файловой системе без ссылок остаётся честный отказ — затереть чужое
    /// было бы хуже. Для папки обещание слабее: место смотрят вплотную к переезду, и потеряться может только чужая пустая папка.
    pub fn settle(draft: &Path, place: &Path) -> io::Result<Settled> {
        // Сразу ссылкой, без вопросов диску до неё: тот, кто зовёт, до последнего мига вправе передумать.
        let Err(no_link) = fs::hard_link(draft, place) else {
            let draft_stays = fs::remove_file(draft).err();
            return Ok(Settled { draft_stays });
        };
        // Папку ссылкой не назвать.
        if !fs::symlink_metadata(draft)?.is_dir() {
            return Err(no_link);
        }
        if place.symlink_metadata().is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        fs::rename(draft, place)?;
        Ok(Settled::default())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
pub(crate) mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU32, Ordering},
    };

    pub(crate) struct Folder(PathBuf);

    impl Folder {
        pub(crate) fn new() -> Self {
            static NUMBER: AtomicU32 = AtomicU32::new(0);
            let number = NUMBER.fetch_add(1, Ordering::Relaxed);
            let name = format!("fasticreator-free-place-{}-{number}", std::process::id());
            let path = std::env::temp_dir().join(name);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        pub(crate) fn at(&self, name: &str) -> PathBuf {
            self.0.join(name)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    type Way = fn(&Path, &Path) -> io::Result<Settled>;

    /// Обычный путь системы и запасной: обещают они одно и то же.
    fn ways() -> Vec<Way> {
        vec![
            settle,
            #[cfg(unix)]
            |draft, place| unix::step_by_step(rustix::fs::CWD, draft, place),
        ]
    }

    #[test]
    fn a_free_place_is_taken_and_the_draft_is_gone() {
        for way in ways() {
            let folder = Folder::new();
            fs::write(folder.at("draft"), "новое").unwrap();
            let settled = way(&folder.at("draft"), &folder.at("film")).unwrap();
            assert!(settled.draft_stays.is_none());
            assert_eq!(fs::read_to_string(folder.at("film")).unwrap(), "новое");
            assert!(!folder.at("draft").exists());

            fs::create_dir(folder.at("draft")).unwrap();
            fs::write(folder.at("draft/inside"), "новое").unwrap();
            let settled = way(&folder.at("draft"), &folder.at("effect")).unwrap();
            assert!(settled.draft_stays.is_none());
            assert!(folder.at("effect/inside").exists() && !folder.at("draft").exists());
        }
    }

    /// Готовое уже на месте, а черновик не убрать: это не провал. Прежнее имя в папке, где удалять нельзя, а новое — рядом.
    #[cfg(unix)]
    #[test]
    fn a_draft_that_stays_is_not_a_failure() {
        use std::os::unix::fs::PermissionsExt;
        let folder = Folder::new();
        let drafts = folder.at("drafts");
        fs::create_dir(&drafts).unwrap();
        fs::write(drafts.join("draft"), "новое").unwrap();
        let locked = |mode| fs::set_permissions(&drafts, fs::Permissions::from_mode(mode));
        locked(0o500).unwrap();
        // Хозяину компьютера права не помеха, и проверять тогда нечего.
        let is_locked = fs::write(drafts.join("probe"), "").is_err();
        let settled =
            unix::step_by_step(rustix::fs::CWD, &*drafts.join("draft"), &*folder.at("film"));
        locked(0o700).unwrap();
        let settled = settled.unwrap();
        assert_eq!(
            settled.draft_stays.is_some(),
            is_locked,
            "о черновике сказано"
        );
        assert_eq!(fs::read_to_string(folder.at("film")).unwrap(), "новое");
        assert_eq!(drafts.join("draft").exists(), is_locked);
    }

    /// Место было свободно до последнего мига, а заняли его прямо перед переездом. Соседних мест это не касается.
    #[test]
    fn what_came_at_the_last_moment_stays() {
        let folder = Folder::new();
        fs::write(folder.at("draft"), "новое").unwrap();
        let place = folder.at("film");
        let squatted = place.clone();
        test_support::just_before_settling(&place, move || fs::write(squatted, "чужое").unwrap());
        let _ = settle(&folder.at("draft"), &folder.at("neighbour")).unwrap();
        assert!(!place.exists(), "ждали другого места");
        fs::rename(folder.at("neighbour"), folder.at("draft")).unwrap();
        let refused = settle(&folder.at("draft"), &place).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&place).unwrap(), "чужое");
    }

    /// Чужое цело, чем бы оно ни было, и черновик тоже: его ещё можно положить под другим именем.
    #[test]
    fn whatever_lies_there_stays() {
        for way in ways() {
            for draft_is_a_folder in [false, true] {
                let folder = Folder::new();
                let draft = folder.at("draft");
                if draft_is_a_folder {
                    fs::create_dir(&draft).unwrap();
                    fs::write(draft.join("inside"), "новое").unwrap();
                } else {
                    fs::write(&draft, "новое").unwrap();
                }
                fs::write(folder.at("file"), "чужое").unwrap();
                fs::create_dir(folder.at("empty")).unwrap();
                #[cfg(unix)]
                std::os::unix::fs::symlink("nowhere", folder.at("link")).unwrap();
                for taken in ["file", "empty", "link"] {
                    if folder.at(taken).symlink_metadata().is_err() {
                        continue;
                    }
                    let refused = way(&draft, &folder.at(taken)).unwrap_err();
                    assert_eq!(refused.kind(), io::ErrorKind::AlreadyExists, "{taken}");
                }
                assert_eq!(fs::read_to_string(folder.at("file")).unwrap(), "чужое");
                assert_eq!(fs::read_dir(folder.at("empty")).unwrap().count(), 0);
                assert!(draft.exists());
            }
        }
    }
}
