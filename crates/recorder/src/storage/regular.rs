//! Открывает только обычные файлы. Под именем файла чужая рука может оставить что угодно: ссылку в личную папку, именованный
//! канал, на котором чтение встанет навсегда, устройство. Поэтому смотрят дважды: на имя — до открытия и на уже открытое — после,
//! ведь между вопросом и открытием имя могли подменить.
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::Path,
};

/// Идти ли по ссылке, если под именем лежит она.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Links {
    /// Для своих файлов: ссылку сюда мог положить только чужой.
    Refuse,
    /// Для файлов человека: он вправе хранить их где угодно. Обычным обязан быть файл, на который ссылка ведёт.
    Follow,
}

impl Links {
    fn about(self, path: &Path) -> io::Result<fs::Metadata> {
        match self {
            Self::Refuse => fs::symlink_metadata(path),
            Self::Follow => fs::metadata(path),
        }
    }
}

/// Для чтения.
pub fn open(path: &Path, links: Links) -> io::Result<File> {
    of_a_regular_file(&links.about(path)?)?;
    opened(path, OpenOptions::new().read(true), links)
}

/// Для замка: файла может ещё не быть.
pub(super) fn open_or_create(path: &Path) -> io::Result<File> {
    let links = Links::Refuse;
    match links.about(path) {
        Ok(known) => of_a_regular_file(&known)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut options = OpenOptions::new();
    opened(
        path,
        options.write(true).create(true).truncate(false),
        links,
    )
}

fn opened(path: &Path, options: &mut OpenOptions, links: Links) -> io::Result<File> {
    let file = without_waiting(options, links).open(path)?;
    of_a_regular_file(&file.metadata()?)?;
    Ok(file)
}

fn of_a_regular_file(about: &fs::Metadata) -> io::Result<()> {
    if about.is_file() {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        "not a regular file",
    ))
}

/// Подставленный канал не держит: без `NONBLOCK` открытие ждало бы, пока в него начнут писать. А по ссылке идут, только если разрешили.
#[cfg(unix)]
fn without_waiting(options: &mut OpenOptions, links: Links) -> &mut OpenOptions {
    use rustix::fs::OFlags;
    use std::os::unix::fs::OpenOptionsExt as _;
    let flags = match links {
        Links::Refuse => OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Links::Follow => OFlags::NONBLOCK,
    };
    options.custom_flags(flags.bits().cast_signed())
}

#[cfg(windows)]
fn without_waiting(options: &mut OpenOptions, links: Links) -> &mut OpenOptions {
    use std::os::windows::fs::OpenOptionsExt as _;
    /// `FILE_FLAG_OPEN_REPARSE_POINT` из `winbase.h`: открыть саму ссылку, а не то, на что она указывает.
    const THE_LINK_ITSELF: u32 = 0x0020_0000;
    match links {
        Links::Refuse => options.custom_flags(THE_LINK_ITSELF),
        Links::Follow => options,
    }
}

#[cfg(not(any(unix, windows)))]
fn without_waiting(options: &mut OpenOptions, _: Links) -> &mut OpenOptions {
    options
}
