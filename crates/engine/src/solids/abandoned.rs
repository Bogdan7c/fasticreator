//! Недописанное прежними версиями программы: их закрывали посреди записи, и начатый файл оставался лежать. О своих черновиках программа теперь помнит сама.
//!
//! Папка рядом с проектом принадлежит человеку, и в ней бывает что угодно. Поэтому убирают только то, в чём уверены: имя, какое давала прежняя версия, начало нашего файла, давно не
//! тронуто, и того, кто писал, уже нет. Не сошлось хоть одно — файл остаётся.
use super::{
    head::Edition,
    shelf::{EXTENSION, is_first_name, is_name},
};
use std::{
    fs::{self, DirEntry, File},
    io::{self, Read as _},
    path::{Path, PathBuf},
    time::Duration,
};

/// Конец имени, под которым прежняя версия писала файл. Полностью оно было «отпечаток.номер процесса-part».
const UNFINISHED: &str = "-part";

/// Конец имени испорченного файла, который отставили, чтобы на его место встал новый. Полностью оно «имя файла.номер процесса-aside».
const ASIDE: &str = "-aside";

/// Куда отставляют испорченный файл: в той же папке, под именем, которого показ не прочтёт.
pub(super) fn aside_of(place: &Path) -> PathBuf {
    let name = place.file_stem().unwrap_or_default().to_string_lossy();
    place.with_file_name(format!("{name}.{}{ASIDE}", std::process::id()))
}

/// Решает судьбу отставленного файла: место занял новый — прежний больше ни к чему, не занял — прежний возвращается.
pub(super) fn settle_aside(former: &Path, place: &Path) -> io::Result<()> {
    if place.try_exists()? {
        fs::remove_file(former)
    } else {
        fs::rename(former, place)
    }
}

/// Живой писатель дополнял свой файл каждые несколько секунд. Не настройка: видно это только по месту на диске.
const ABANDONED: Duration = Duration::from_secs(600);

/// Убирает брошенное из этой папки и говорит, сколько файлов убрали. Не убралось что-то одно — остальным это не мешает: место займут, но и только.
pub(super) fn sweep(folder: &Path) -> usize {
    let files = match fs::read_dir(folder) {
        Ok(files) => files,
        // Папки может и не быть: никто ещё ничего не закреплял.
        Err(error) if error.kind() == io::ErrorKind::NotFound => return 0,
        Err(error) => {
            eprintln!("Брошенное в {} не найти: {error}", folder.display());
            return 0;
        }
    };
    let mut removed = 0;
    for file in files.flatten() {
        give_back(&file);
        // Не разобрались, чьё это, — значит, чужое.
        if !is_abandoned(&file).unwrap_or(false) {
            continue;
        }
        match fs::remove_file(file.path()) {
            Ok(()) => removed += 1,
            Err(error) => eprintln!("{} не удалён: {error}", file.path().display()),
        }
    }
    removed
}

/// Программу закрыли, пока новый файл вставал на место испорченного. Не встал — прежний возвращается, встал — прежний больше ни к чему.
fn give_back(file: &DirEntry) {
    let name = file.file_name();
    let former = name.to_str().and_then(|name| {
        let (name, writer) = name.strip_suffix(ASIDE)?.split_once('.')?;
        let writer: u32 = writer.parse().ok()?;
        (is_name(name) && !is_alive(writer)).then_some(name)
    });
    let Some(former) = former else {
        return;
    };
    let path = file.path();
    let place = path.with_file_name(former).with_extension(EXTENSION);
    if let Err(error) = settle_aside(&path, &place) {
        eprintln!("{} так и лежит в стороне: {error}", path.display());
    }
}

fn is_abandoned(file: &DirEntry) -> io::Result<bool> {
    let name = file.file_name();
    let Some(writer) = name.to_str().and_then(writer_of) else {
        return Ok(false);
    };
    // Ссылка вела бы к чужому файлу: сама она не файл.
    let about = file.metadata()?;
    // Время из будущего бывает после перевода часов: такой файл не трогаем.
    let age = about.modified()?.elapsed();
    let is_old = age.is_ok_and(|age| age > ABANDONED);
    Ok(about.is_file() && is_old && !is_alive(writer) && begins_as_ours(&file.path())?)
}

/// Номер процесса из имени недописанного файла. `None` — имя не наше.
fn writer_of(name: &str) -> Option<u32> {
    let (key, writer) = name.strip_suffix(UNFINISHED)?.split_once('.')?;
    is_first_name(key).then(|| writer.parse().ok())?
}

/// Работает ли процесс с таким номером. Номер мог достаться и чужому: тогда файл полежит ещё.
fn is_alive(process: u32) -> bool {
    Path::new("/proc").join(process.to_string()).exists()
}

/// Записи хватило хотя бы на начало метки, и это наша метка. Пустой файл — тоже начатый.
fn begins_as_ours(path: &Path) -> io::Result<bool> {
    let mark = Edition::First.mark();
    let mut start = Vec::with_capacity(mark.len());
    let most = mark.len() as u64;
    File::open(path)?.take(most).read_to_end(&mut start)?;
    Ok(mark.starts_with(&start))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    const MARK: &[u8] = Edition::First.mark();

    use std::{path::PathBuf, time::SystemTime};

    /// Больше номера у процесса не бывает.
    const NOBODY: u32 = u32::MAX;

    fn aged(folder: &TempDir, name: &str, text: &[u8]) -> PathBuf {
        let path = folder.path().join(name);
        fs::write(&path, text).unwrap();
        let file = File::options().write(true).open(&path).unwrap();
        let long_ago = SystemTime::now() - Duration::from_secs(3_600);
        file.set_modified(long_ago).unwrap();
        path
    }

    /// Уходит только недописанное, которое точно наше и точно брошено. Всё, в чём есть сомнение, остаётся, и сказано, сколько убрали.
    #[test]
    fn only_what_is_surely_abandoned_goes() {
        let folder = TempDir::new("abandoned");
        let ours = |key: &str, writer: u32| format!("{key}.{writer}{UNFINISHED}");
        let gone = [
            aged(&folder, &ours("00000000000000aa", NOBODY), MARK),
            aged(&folder, &ours("00000000000000ab", NOBODY), b"FASTI"),
            aged(&folder, &ours("00000000000000ac", NOBODY), b""),
        ];
        let alive = std::process::id();
        let mut stay = vec![
            // Пишет живой процесс, просто давно.
            aged(&folder, &ours("00000000000000ba", alive), MARK),
            // Имя наше, а внутри чужое.
            aged(&folder, &ours("00000000000000bb", NOBODY), b"my own notes"),
            // Чужие имена с таким же концом.
            aged(&folder, "second-part", MARK),
            aged(&folder, "00000000000000bc.final-part", MARK),
            aged(&folder, "chapter.1-part", MARK),
            // Готовая физика.
            aged(&folder, "00000000000000bd.physics", MARK),
        ];
        let fresh = folder.path().join(ours("00000000000000be", NOBODY));
        fs::write(&fresh, MARK).unwrap();
        stay.push(fresh);
        let inside = folder.path().join(ours("00000000000000bf", NOBODY));
        fs::create_dir(&inside).unwrap();
        stay.push(inside);

        assert_eq!(sweep(folder.path()), gone.len());
        assert!(gone.iter().all(|path| !path.exists()));
        for path in stay {
            assert!(path.exists(), "{}", path.display());
        }
        assert_eq!(sweep(&folder.path().join("no such folder")), 0);
    }
    /// Программа упала, пока меняла испорченный файл на новый. Не успел новый встать — прежний возвращается, успел — уходит. Пока она жива, его не трогают.
    #[test]
    fn a_file_set_aside_is_not_lost() {
        let folder = TempDir::new("abandoned-aside");
        let aside = |key: &str, writer: u32| {
            let name = format!("{key}.{writer}{ASIDE}");
            aged(&folder, &name, key.as_bytes())
        };
        let [alone, replaced, alive] = ["00000000000000aa", "00000000000000ab", "00000000000000ac"];
        aside(alone, NOBODY);
        aside(replaced, NOBODY);
        let kept = aside(alive, std::process::id());
        let place = |key: &str| folder.path().join(key).with_extension(EXTENSION);
        fs::write(place(replaced), "новый").unwrap();
        sweep(folder.path());
        assert_eq!(fs::read_to_string(place(alone)).unwrap(), alone);
        assert_eq!(fs::read_to_string(place(replaced)).unwrap(), "новый");
        assert!(kept.exists() && !place(alive).exists());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 3);
    }
}
