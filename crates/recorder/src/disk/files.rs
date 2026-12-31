//! Файлы журнала в папке: чьи они и о каком времени.
//!
//! Своим файл делает подпись внутри, а не имя: `backup.fcjournal` мог положить сюда и человек. Стирают только подписанное, а то, что не
//! прочлось, не трогают.
use crate::{
    block::{BlockKind, Part, SIGNATURE, parts},
    chapter::period_of,
    coverage::FileNumber,
    entry::Period,
    storage::{Storage, is_flat},
};
use std::{
    io::{self, Read as _},
    time::SystemTime,
};

const EXTENSION: &str = ".fcjournal";

/// Похож ли файл по имени на файл журнала. Читать его можно, а стирать — нет: чей он, говорит [`is_ours`].
pub(crate) fn is_journal_file(name: &str) -> bool {
    is_flat(name)
        && name
            .strip_suffix(EXTENSION)
            .is_some_and(|name| !name.is_empty())
}

/// Имя файла запуска: по алфавиту файлы идут по порядку.
pub(super) fn file_name(run: &str, number: FileNumber) -> String {
    let FileNumber(number) = number;
    format!("{run}-{number:06}{EXTENSION}")
}

/// Запуск и номер файла в нём. `None` — имя придумано не здесь.
pub(crate) fn run_and_number(name: &str) -> Option<(&str, FileNumber)> {
    let (run, number) = name.strip_suffix(EXTENSION)?.rsplit_once('-')?;
    Some((run, FileNumber(number.parse().ok()?)))
}

/// Записан ли файл рекордером: этого или прошлого запуска, этой версии или другой.
pub(super) fn is_ours(storage: &mut dyn Storage, name: &str) -> io::Result<bool> {
    let mut beginning = [0; SIGNATURE.len()];
    match storage.open(name)?.read_exact(&mut beginning) {
        Ok(()) => Ok(beginning == *SIGNATURE),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(error) => Err(error),
    }
}

/// О каком времени файл рассказывает.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Span {
    /// Ещё не смотрели: читать ради этого весь файл стоит, лишь когда его могут удерживать.
    Unread,
    /// `None` — глав в нём нет.
    Told(Option<Period>),
    /// Файл не прочёлся.
    Unreadable,
}

/// Файл, который уже лежит в папке.
#[derive(Clone, Debug)]
pub(super) struct Kept {
    pub name: String,
    pub bytes: u64,
    pub modified: Option<SystemTime>,
    pub span: Span,
}

impl Kept {
    /// Запуск, который его записал. Время у каждого запуска своё.
    pub fn run(&self) -> Option<&str> {
        run_and_number(&self.name).map(|(run, _)| run)
    }
}

/// Файлы журнала, старые раньше новых: время запуска стоит в начале имени. О `known` уже знают, что они свои.
pub(super) fn kept_files(storage: &mut dyn Storage, known: &[Kept]) -> io::Result<Vec<Kept>> {
    let mut files = Vec::new();
    for file in storage.files()? {
        if !is_journal_file(&file.name) {
            continue;
        }
        let known = known.iter().find(|known| known.name == file.name);
        // Не прочлось — считается чужим: в счёт квоты не идёт и под уборку не попадает.
        if known.is_none() && !is_ours(storage, &file.name).unwrap_or(false) {
            continue;
        }
        files.push(Kept {
            name: file.name,
            bytes: file.bytes,
            modified: file.modified,
            span: known.map_or(Span::Unread, |known| known.span),
        });
    }
    files.sort_by(|one, other| one.name.cmp(&other.name));
    Ok(files)
}

/// Читает файл и говорит, о каком он времени.
pub(super) fn span_of(storage: &mut dyn Storage, name: &str) -> Span {
    let mut bytes = Vec::new();
    let read = storage.open(name);
    if read
        .and_then(|mut file| file.read_to_end(&mut bytes))
        .is_err()
    {
        return Span::Unreadable;
    }
    let periods = parts(&bytes).filter_map(|part| match part {
        Part::Block {
            kind: BlockKind::Chapter,
            content,
            ..
        } => period_of(&content).ok(),
        _ => None,
    });
    Span::Told(periods.reduce(Period::joined))
}
