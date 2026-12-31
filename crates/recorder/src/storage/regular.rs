//! Открывает только обычные файлы. Под именем файла чужая рука может оставить что угодно: ссылку в личную папку, именованный
//! канал, на котором чтение встанет навсегда, устройство. Поэтому смотрят дважды: на имя — до открытия и на уже открытое — после,
//! ведь между вопросом и открытием имя могли подменить.
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::Path,
};

/// Для чтения.
pub(super) fn open(path: &Path) -> io::Result<File> {
    of_a_regular_file(&fs::symlink_metadata(path)?)?;
    opened(path, OpenOptions::new().read(true))
}

/// Для замка: файла может ещё не быть.
pub(super) fn open_or_create(path: &Path) -> io::Result<File> {
    match fs::symlink_metadata(path) {
        Ok(known) => of_a_regular_file(&known)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut options = OpenOptions::new();
    opened(path, options.write(true).create(true).truncate(false))
}

fn opened(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    let file = without_following(options).open(path)?;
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

/// Ссылка не ведёт никуда, а подставленный канал не держит: без `NONBLOCK` открытие ждало бы, пока в него начнут писать.
#[cfg(unix)]
fn without_following(options: &mut OpenOptions) -> &mut OpenOptions {
    use rustix::fs::OFlags;
    use std::os::unix::fs::OpenOptionsExt as _;
    let flags = OFlags::NOFOLLOW | OFlags::NONBLOCK;
    options.custom_flags(flags.bits().cast_signed())
}

#[cfg(windows)]
fn without_following(options: &mut OpenOptions) -> &mut OpenOptions {
    use std::os::windows::fs::OpenOptionsExt as _;
    /// `FILE_FLAG_OPEN_REPARSE_POINT` из `winbase.h`: открыть саму ссылку, а не то, на что она указывает.
    const THE_LINK_ITSELF: u32 = 0x0020_0000;
    options.custom_flags(THE_LINK_ITSELF)
}

#[cfg(not(any(unix, windows)))]
fn without_following(options: &mut OpenOptions) -> &mut OpenOptions {
    options
}
