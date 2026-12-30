//! Входные файлы проекта в отчёте: вместо содержимого — ссылки и, отдельно от них, отпечатки.
use document::{model::project::Project, project_file::FilePrint};
use recorder::Cancel;
use serde::Serialize;
use std::{
    fs::{File, Metadata},
    io::{self, Read as _, Seek as _, SeekFrom},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

/// Столько читают в начале, в середине и в конце файла. Не настройка: по отпечатку файлы сравнивают между собой, и считать его
/// все обязаны одинаково. Целиком большой файл читался бы минутами.
const PIECE: u64 = 256 << 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Lies {
    Here,
    /// Файла нет на месте.
    Missing,
    /// Файл есть, а прочитать его нельзя.
    NoAccess,
    /// У источника нет пути.
    NeverLinked,
}

/// Одна ссылка. Имени и пути здесь нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct InputLink {
    pub id: u64,
    pub kind: String,
    pub duration_ticks: i64,
    pub state: Lies,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub extension: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    /// Отпечаток лежит в отчёте отдельно ([`InputPrint`]).
    #[serde(skip)]
    pub print: Option<String>,
    /// Файл записали уже после беды: тогда он был другим.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub changed_since: bool,
}

/// Отпечаток того же файла. Отдельно, потому что по нему файл узнает всякий, у кого есть такой же: программе его не отдают.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct InputPrint<'a> {
    pub id: u64,
    /// SHA-256 длины и трёх кусков: начала, середины и конца.
    pub sha256_of_ends: &'a str,
}

/// Отпечатки тех файлов, которые удалось прочесть.
pub(super) fn prints(links: &[InputLink]) -> Vec<InputPrint<'_>> {
    let read = links.iter().filter_map(|link| {
        Some(InputPrint {
            id: link.id,
            sha256_of_ends: link.print.as_deref()?,
        })
    });
    read.collect()
}

/// Имя и место того же файла: отдельно, потому что без согласия человека их не отдают.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct InputName {
    pub id: u64,
    pub name: String,
    pub path: Option<String>,
}

/// Смотрит на файлы проекта. `happened` — миг беды.
pub(super) fn links(project: &Project, happened: SystemTime, cancel: &Cancel) -> Vec<InputLink> {
    let sources = project.media_sources();
    let each = sources.iter().take_while(|_| !cancel.is_cancelled());
    each.map(|source| {
        let path = source.asset_path().map(Path::new);
        let looked = path.map(look);
        let (state, seen) = match looked {
            None => (Lies::NeverLinked, None),
            Some(Ok(seen)) => (Lies::Here, Some(seen)),
            Some(Err(error)) if error.kind() == io::ErrorKind::NotFound => (Lies::Missing, None),
            Some(Err(_)) => (Lies::NoAccess, None),
        };
        InputLink {
            id: source.id().value(),
            kind: format!("{:?}", source.kind()).to_lowercase(),
            duration_ticks: source.duration().ticks(),
            state,
            extension: path.and_then(extension_of),
            bytes: seen.as_ref().map(|(file, _)| file.len()),
            changed_since: seen.as_ref().is_some_and(|(file, _)| {
                let written = file.modified().unwrap_or(UNIX_EPOCH);
                written > happened
            }),
            print: seen.map(|(_, print)| print),
        }
    })
    .collect()
}

pub(super) fn names(project: &Project) -> Vec<InputName> {
    let sources = project.media_sources();
    let names = sources.iter().map(|source| InputName {
        id: source.id().value(),
        name: source.name().to_owned(),
        path: source.asset_path().map(str::to_owned),
    });
    names.collect()
}

/// Расширение говорит о виде файла, а не о человеке, пока оно похоже на расширение.
fn extension_of(path: &Path) -> Option<String> {
    let extension = path.extension()?.to_str()?;
    let is_usual = extension.len() <= 5 && extension.chars().all(|own| own.is_ascii_alphanumeric());
    is_usual.then(|| extension.to_lowercase())
}

fn look(path: &Path) -> io::Result<(Metadata, String)> {
    let mut file = File::open(path)?;
    let about = file.metadata()?;
    let length = about.len();
    let mut read = length.to_le_bytes().to_vec();
    let mut places = vec![
        0,
        (length / 2).saturating_sub(PIECE / 2),
        length.saturating_sub(PIECE),
    ];
    places.dedup();
    for place in places {
        file.seek(SeekFrom::Start(place))?;
        (&mut file).take(PIECE).read_to_end(&mut read)?;
    }
    Ok((about, FilePrint::of(&read).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;
    use std::fs;

    #[test]
    fn a_print_changes_with_the_length_and_with_either_end() {
        let folder = TempDir::new("inputs");
        let path = folder.path().join("own.bin");
        let print = |content: &[u8]| {
            fs::write(&path, content).unwrap();
            look(&path).unwrap().1
        };
        let mut long = vec![7_u8; 3 * PIECE as usize];
        let first = print(&long);
        assert_eq!(first.len(), 64);
        assert_eq!(first, print(&long));
        *long.last_mut().unwrap() = 8;
        assert_ne!(first, print(&long));
        long.push(8);
        let longer = print(&long);
        long[0] = 1;
        assert_ne!(longer, print(&long));
        assert_ne!(print(b""), print(b"1"));
    }

    #[test]
    fn a_strange_extension_is_not_told() {
        let told = |path: &str| extension_of(Path::new(path));
        assert_eq!(told("/a/b.MP4").as_deref(), Some("mp4"));
        assert_eq!(told("/a/b.my secret"), None);
        assert_eq!(told("/a/b"), None);
    }
}
