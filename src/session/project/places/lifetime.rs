//! Сколько проживёт то, что положили на диск: до перезагрузки или пока не уберут.
use super::SafePlaces;
#[cfg(test)]
use super::Step;
use crate::terminal::say;
use document::atomic_file::reaches_the_disk;
use document::disk::{self, Op};
#[cfg(not(target_os = "linux"))]
use std::path::PathBuf;
use std::{io::ErrorKind, path::Path};

/// Сколько копия проживёт на своём месте.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lifetime {
    /// Пока её не уберут.
    Lasting,
    /// До перезагрузки: папка лежит в памяти, а не на диске.
    UntilRestart,
    /// Диск не ответил, где она лежит. Надёжной такую не считают, а копию в ней не убирают ради ненадёжной.
    Unknown,
}

impl Lifetime {
    /// Годится ли место, когда просили прожить `wanted`. Не узнать, сколько оно проживёт, — значит, надёжным его не назвать.
    pub(super) fn suits(self, wanted: Self) -> bool {
        match wanted {
            Self::Lasting => self == Self::Lasting,
            Self::UntilRestart | Self::Unknown => self != Self::Lasting,
        }
    }
}

impl SafePlaces {
    /// Сколько проживёт файл, который здесь лежит: копия или сам проект. Спрашивает диск.
    pub fn lifetime_of(&self, file: &Path) -> Lifetime {
        let folder = file.parent().unwrap_or(file);
        let known = self.known().find(|place| folder == place.folder);
        known.unwrap_or_else(|| self.beside(folder)).lifetime()
    }

    /// Проживёт ли файл не меньше, чем копия `spare`, и дошёл ли он до диска целиком, вместе с именем. О самой копии ничего не известно — он обязан пережить и перезагрузку.
    ///
    /// Что в файле лежит, здесь не смотрят: это спрашивают последним, когда диск ответил на всё остальное.
    pub(in super::super) fn outlives(&self, file: &Path, spare: Option<&Path>) -> bool {
        let is_enough = match self.lifetime_of(file) {
            Lifetime::Lasting => true,
            // То, что сотрёт перезагрузка, заменяет только такое же.
            Lifetime::UntilRestart => {
                spare.is_some_and(|spare| self.lifetime_of(spare) == Lifetime::UntilRestart)
            }
            Lifetime::Unknown => false,
        };
        is_enough && self.is_on_the_disk(file)
    }

    fn is_on_the_disk(&self, file: &Path) -> bool {
        #[cfg(test)]
        if self.disk.comes_to(Step::Confirm, file).is_err() {
            return false;
        }
        let confirmed = reaches_the_disk(file);
        if let Err(error) = &confirmed {
            say(format_args!(
                "The disk did not confirm {}, so the copies stay: {error}",
                file.display()
            ));
        }
        confirmed.is_ok()
    }
}
/// Сколько проживёт папка: на диске она или в памяти, которую сотрёт перезагрузка. Самой папки может ещё не быть, тогда смотрят на ту, где её заведут.
#[cfg(target_os = "linux")]
pub(super) fn lifetime_on_disk(folder: &Path) -> Lifetime {
    /// Номера файловых систем в памяти: tmpfs и ramfs. Их назначило ядро Linux.
    const IN_MEMORY: [u32; 2] = [0x0102_1994, 0x8584_58f6];
    for folder in folder.ancestors() {
        match disk::touch(Op::AskDisk, folder, || Ok(rustix::fs::statfs(folder)?)) {
            Ok(disk) => {
                let kind = u32::try_from(disk.f_type);
                return match kind.is_ok_and(|kind| IN_MEMORY.contains(&kind)) {
                    true => Lifetime::UntilRestart,
                    false => Lifetime::Lasting,
                };
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return Lifetime::Unknown,
        }
    }
    Lifetime::Unknown
}

/// Узнать это мы умеем только под Linux. Здесь ненадёжной считают любую временную папку, и общую, и свою: систему, которая её чистит, не переспоришь, а лишнее предупреждение
/// дешевле пропавшей работы.
#[cfg(not(target_os = "linux"))]
pub(super) fn lifetime_on_disk(folder: &Path) -> Lifetime {
    // Ссылок среди временных папок хватает: в macOS это и сама `/tmp`.
    let real = folder
        .ancestors()
        .find_map(|folder| match disk::canonicalize(folder) {
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            found => Some(found),
        });
    let Some(Ok(real)) = real else {
        return Lifetime::Unknown;
    };
    let temporary = ["/tmp", "/var/tmp"].map(PathBuf::from);
    let mut temporary = temporary.into_iter().chain([std::env::temp_dir()]);
    match temporary.any(|own| disk::canonicalize(own).is_ok_and(|own| real.starts_with(own))) {
        true => Lifetime::UntilRestart,
        false => Lifetime::Lasting,
    }
}
