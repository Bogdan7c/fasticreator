//! Безопасная замена файла на диске: временный файл рядом с целевым, сброс на диск, переименование.
//!
//! Один способ замены на весь проект: и файл проекта, и настройки рабочего пространства
//! доверяют ему. Читатель видит либо прежнее содержимое файла, либо новое целиком:
//! неудачная запись не оставляет обрезанный файл и не портит предыдущий. Права и, где можно, владелец у нового те же.
//!
//! Модуль намеренно ничего не знает о содержимом: он получает готовые байты и путь.
//! Поэтому причины отказа остаются простыми (`io::Error`), а свой язык ошибок
//! («документ не собирается», «версия не поддерживается») живёт у владельца формата.

// Импортируем отпечаток: им различаются укороченные имена.
use crate::disk;
use sha2::{Digest as _, Sha256};
// Импортируем имя файла, которое не обязано быть текстом.
use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
// Импортируем работу с файлами: создание временного файла и его переименование.
use std::fs::{self, Metadata, OpenOptions};
// Импортируем запись байтов (содержимое пишется целиком и сбрасывается на диск) и отказы системы.
use std::io;
// Импортируем пути: модуль работает с путями, а не со строками.
use std::path::{Path, PathBuf};
// Импортируем счётчик: он различает временные файлы внутри одного процесса.
use std::sync::atomic::{AtomicU64, Ordering};
// Импортируем системное время: им отмечается момент, когда файл действительно заменён.
use std::time::SystemTime;

/// До скольких байт режут имя, которое диск не взял целиком. Не настройка: столько берут ext4, btrfs и APFS, а NTFS и exFAT —
/// столько же знаков, то есть заведомо не меньше.
pub const LONGEST_NAME: usize = 255;

/// Сколько знаков отпечатка стоит в укороченном имени.
const PRINT_BYTES: usize = 4;

/// Имя не длиннее `most` байт. Пока влезает, оно ровно прежнее: по нему находят замки и записки, оставленные раньше. Не
/// влезает — режется по границе знака, а в конце встаёт отпечаток всего имени, чтобы два длинных имени с общим началом не
/// стали одним. Правило на всех системах одно.
pub fn fit_name(name: &OsStr, most: usize) -> Cow<'_, OsStr> {
    if name.len() <= most {
        return Cow::Borrowed(name);
    }
    Cow::Owned(cut_name(name, most))
}

fn cut_name(name: &OsStr, most: usize) -> OsString {
    let mut print = String::from("~");
    for byte in &Sha256::digest(name.as_encoded_bytes())[..PRINT_BYTES] {
        print.push_str(&format!("{byte:02x}"));
    }
    let room = most.saturating_sub(print.len());
    let mut kept = String::new();
    for sign in name.to_string_lossy().chars() {
        if kept.len() + sign.len_utf8() > room {
            break;
        }
        kept.push(sign);
    }
    format!("{kept}{print}").into()
}

/// Имя соседнего файла, укороченное до предела: `before`, имя, `after`. `before` и `after` — из латиницы.
///
/// Укорачивают имя в нижнем регистре, и отпечаток, и начало: на диске без различия регистра имя другими буквами — тот же
/// файл, и замок у него должен быть тот же. Где регистр различают, два длинных файла, отличающиеся только заглавными,
/// получат одного соседа: второй откажет «занят», данные не пострадают.
pub fn sibling_name(name: &OsStr, before: &str, after: &str) -> OsString {
    let room = LONGEST_NAME.saturating_sub(before.len() + after.len());
    let mut sibling = OsString::from(before);
    if name.len() <= room {
        sibling.push(name);
    } else {
        // Не юникод регистра не имеет: такое имя берут как есть.
        let folded = name
            .to_str()
            .map(|name| OsString::from(name.to_lowercase()));
        sibling.push(cut_name(folded.as_deref().unwrap_or(name), room));
    }
    sibling.push(after);
    sibling
}

/// Делает что-то с соседом файла `name`: сначала под полным именем `before`, имя, `after`, а под укороченным — только когда
/// полное не приняла сама система. Сосед длиннее самого файла, и без этого у файла с самым длинным именем не было бы ни
/// черновика записи, ни замка. Заранее не угадывают: NTFS, exFAT и сетевая папка считают знаки, а не байты, и по системе, на
/// которой идёт программа, этого не узнать. Имя, которое диск берёт целиком, берут все сборки — и запирают один замок.
pub fn with_sibling<T>(
    name: &OsStr,
    before: &str,
    after: &str,
    mut attempt: impl FnMut(&OsStr) -> io::Result<T>,
) -> io::Result<T> {
    let mut whole = OsString::from(before);
    whole.push(name);
    whole.push(after);
    let short = sibling_name(name, before, after);
    match attempt(&whole) {
        Err(error) if short != whole && refuses_length(&error) => attempt(&short),
        done => done,
    }
}

/// Отказала ли система из-за длины имени. Только этот отказ — повод укоротить.
fn refuses_length(error: &io::Error) -> bool {
    // NTFS на слишком длинную часть пути отвечает `ERROR_INVALID_NAME`, на слишком длинный путь — `ERROR_FILENAME_EXCED_RANGE`.
    // Вид `InvalidFilename` у `std` здесь шире: в него попадает и `ERROR_BAD_PATHNAME`.
    #[cfg(windows)]
    return matches!(error.raw_os_error(), Some(123 | 206));
    // Здесь этот вид — ровно `ENAMETOOLONG`.
    #[cfg(not(windows))]
    return error.kind() == io::ErrorKind::InvalidFilename;
}

/// Почему файл прежний. Одно исключение: диск не подтвердил, что новый до него дошёл ([`is_unconfirmed`]), — тогда новый уже на месте.
#[derive(Debug)]
pub enum ReplaceError<Why> {
    Disk(std::io::Error),
    /// Заменять не разрешили.
    Refused(Why),
}

// Заменяем файл новым содержимым и сообщаем время успешной замены.
// Отказ приходит видом ошибки ввода-вывода: путь и его смысл знает вызывающий код.
pub fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<SystemTime> {
    let agreed = || Ok::<(), std::convert::Infallible>(());
    replace_if(path, bytes, agreed).map_err(|refused| match refused {
        ReplaceError::Disk(error) => error,
        ReplaceError::Refused(never) => match never {},
    })
}

/// То же, но файл видит один хозяин: в нём названы его папки.
pub fn replace_private(path: &Path, bytes: &[u8]) -> io::Result<SystemTime> {
    let (temporary, mut file) = draft_in(path.parent().unwrap_or(Path::new(".")))?;
    #[cfg(unix)]
    let closed = file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600));
    #[cfg(not(unix))]
    let closed = Ok(());
    let written = closed
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| file.sync_all());
    drop(file);
    let moved = written.and_then(|()| disk::rename(&temporary, path));
    if moved.is_err() {
        discard_temporary(&temporary);
    }
    moved?;
    folder_remembers(path)?;
    Ok(SystemTime::now())
}

/// То же, но права файлу даёт сосед `like`, каким бы ни был прежний: рассказ о закрытом файле закрыт так же, как и он сам.
pub fn replace_like(path: &Path, bytes: &[u8], like: &Path) -> std::io::Result<SystemTime> {
    let look = disk::metadata(like)?;
    let agreed = || Ok::<(), std::convert::Infallible>(());
    put(path, bytes, Some(&look), agreed).map_err(|refused| match refused {
        ReplaceError::Disk(error) => error,
        ReplaceError::Refused(never) => match never {},
    })
}

/// То же, но перед самой заменой спрашивает, можно ли: новое содержимое к этому мигу уже на диске.
pub fn replace_if<Why>(
    path: &Path,
    bytes: &[u8],
    may_replace: impl FnOnce() -> Result<(), Why>,
) -> Result<SystemTime, ReplaceError<Why>> {
    // Прежнего могло и не быть: тогда права новому раздаёт система.
    let former = disk::metadata(path).ok();
    put(path, bytes, former.as_ref(), may_replace)
}

/// Готовый файл или папка встаёт на место, только если оно свободно в этот миг: занято — `AlreadyExists`, и чужое цело.
pub use free_place::{Settled, settle};

mod reaching;
#[cfg(any(test, feature = "test-support"))]
pub use reaching::faults;
use reaching::folder_remembers;
pub use reaching::{is_unconfirmed, reaches_the_disk};

/// Щель перед самым переездом: проверкам.
#[cfg(feature = "test-support")]
pub use free_place::test_support;

/// Черновик для тех, кто пишет не проект и не копию: у двери к диску их не считают.
pub fn new_draft(folder: &Path) -> std::io::Result<(PathBuf, fs::File)> {
    draft_in(folder).map(|(draft, file)| (draft, file.into_inner()))
}

/// Заводит в папке черновик: файл, которого там ещё не было. В уже лежащий не пишут никогда, даже в похожий на свой: он мог остаться вторым
/// именем готового файла.
fn draft_in(folder: &Path) -> std::io::Result<(PathBuf, disk::File)> {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    loop {
        let number = COUNTER.fetch_add(1, Ordering::Relaxed);
        // Точка в начале прячет черновик от слежения за папкой.
        let draft = folder.join(format!(".{}-{number}.part", std::process::id()));
        match disk::File::create_new(&draft) {
            Ok(file) => return Ok((draft, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

/// Кладёт новый файл. Место, занятое к этому мигу чем угодно, остаётся как есть: `AlreadyExists`.
pub fn put_new(path: &Path, bytes: &[u8]) -> std::io::Result<SystemTime> {
    put_new_if(path, bytes, &|| Ok(()))
}

/// `may_put` спрашивают последним, когда новый файл уже на диске и ждать больше нечего.
fn put_new_if(
    path: &Path,
    bytes: &[u8],
    may_put: &dyn Fn() -> io::Result<()>,
) -> io::Result<SystemTime> {
    let (temporary, mut file) = draft_in(path.parent().unwrap_or(Path::new(".")))?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let settled = written
        .and_then(|()| may_put())
        .and_then(|()| disk::touch_moving((&temporary, path), || settle(&temporary, path)));
    // После переезда убирать нечего. А не легло или черновик остался рядом с готовым — лишний файл там не нужен.
    discard_temporary(&temporary);
    // Черновик мог остаться рядом с готовым; готового это не портит, и убрать его уже пробовали.
    drop(settled?);
    folder_remembers(path)?;
    Ok(SystemTime::now())
}

/// Кладёт файл, только если место свободно: чужого не заменяют, занято — `AlreadyExists`.
///
/// Бывают диски и папки, где неделимо так не умеют: флешка, облачная или сетевая. Туда всё равно сохраняют: имя сначала
/// занимают своим пустым файлом, и уже на его место переезжает черновик.
///
/// `may_put` спрашивают перед каждой попыткой занять место, последним. Отказал — место остаётся свободным, а ошибка возвращается как есть.
pub fn put_if_free(
    path: &Path,
    bytes: &[u8],
    may_put: &dyn Fn() -> io::Result<()>,
) -> io::Result<SystemTime> {
    match put_new_if(path, bytes, may_put) {
        Ok(written_at) => Ok(written_at),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Err(error),
        // Файл уже на месте, и занимать его второй раз незачем.
        Err(error) if is_unconfirmed(&error) => Err(error),
        // Причина другая — запасной путь назовёт её ещё раз, если она не в переезде.
        Err(_) => {
            may_put()?;
            claim_and_fill(path, || write_draft(path, bytes, None), may_put)
        }
    }
}

/// Занимает имя пустым файлом и ставит на его место черновик, который пишет `draft`.
///
/// Свободно только то, что система сама дала занять: `create_new` отказывает на всём, что там лежит, включая ссылку в
/// никуда, а всякая другая его ошибка — не «свободно». Не вышло — своё пустое убирают, но только своё: не узнать, чей там файл, — он остаётся.
fn claim_and_fill(
    path: &Path,
    draft: impl FnOnce() -> io::Result<PathBuf>,
    may_put: &dyn Fn() -> io::Result<()>,
) -> io::Result<SystemTime> {
    let claim = disk::File::create_new(path)?;
    let ours = claim.metadata().map(|own| Look::of(&own));
    // Файл закрыт до переезда: открытый Windows заменить не даст.
    drop(claim);
    fill_the_claim(path, ours, draft, may_put)
}

/// Ставит черновик на место своей пустышки `ours`.
fn fill_the_claim(
    path: &Path,
    ours: io::Result<Look>,
    draft: impl FnOnce() -> io::Result<PathBuf>,
    may_put: &dyn Fn() -> io::Result<()>,
) -> io::Result<SystemTime> {
    // Своё ли там до сих пор, уже не проверить: пока диск молчал, место мог занять человек. Лишний пустой файл лучше пропавшего чужого.
    let ours = ours?;
    let moved = draft().and_then(|draft| {
        // Пока писали черновик, наше пустое могли убрать и положить своё.
        let replaced = match is_still_claimed(path, &ours) {
            true => may_put().and_then(|()| disk::rename(&draft, path)),
            false => Err(io::ErrorKind::AlreadyExists.into()),
        };
        replaced.inspect_err(|_| discard_temporary(&draft))
    });
    if moved.is_err() && is_still_claimed(path, &ours) {
        discard_temporary(path);
    }
    moved?;
    folder_remembers(path)?;
    Ok(SystemTime::now())
}

/// Лежит ли там всё тот же пустой файл, которым заняли имя.
fn is_still_claimed(path: &Path, ours: &Look) -> bool {
    disk::symlink_metadata(path).is_ok_and(|now| is_our_claim(ours, &Look::of(&now)))
}

/// Каким файл выглядит для системы.
#[derive(Debug, Clone, Copy)]
struct Look {
    is_file: bool,
    length: u64,
    /// Устройство и номер файла на нём. `None` — здесь их не спросить.
    number: Option<(u64, u64)>,
    modified: Option<SystemTime>,
}

impl Look {
    fn of(file: &Metadata) -> Self {
        #[cfg(unix)]
        let number = {
            use std::os::unix::fs::MetadataExt as _;
            Some((file.dev(), file.ino()))
        };
        #[cfg(not(unix))]
        let number = None;
        Self {
            is_file: file.is_file(),
            length: file.len(),
            number,
            modified: file.modified().ok(),
        }
    }
}

/// Своя пустышка — пустой обычный файл, у которого совпал номер или время правки. Одного из двух хватает: облачная и сетевая
/// папка (FUSE, NFS) вправе дать закрытому файлу другой номер, а это как раз те, ради кого есть запасной путь. Непустой не
/// свой никогда.
fn is_our_claim(ours: &Look, now: &Look) -> bool {
    let has_number = ours.number.is_some() && ours.number == now.number;
    let has_time = ours.modified.is_some() && ours.modified == now.modified;
    now.is_file && now.length == 0 && (has_number || has_time)
}

/// `look` — файл, на который новый обязан быть похож.
fn put<Why>(
    path: &Path,
    bytes: &[u8],
    look: Option<&Metadata>,
    may_replace: impl FnOnce() -> Result<(), Why>,
) -> Result<SystemTime, ReplaceError<Why>> {
    // Временный файл лежит рядом с целевым:
    // замена в одном каталоге не пересекает границу файловых систем и потому атомарна.
    // Пишем байты в него: прежнее содержимое в это время не тронуто.
    let temporary = write_draft(path, bytes, look).map_err(ReplaceError::Disk)?;
    if let Err(why) = may_replace() {
        discard_temporary(&temporary);
        return Err(ReplaceError::Refused(why));
    }
    // Заменяем целевой файл одним действием: читатель видит либо прежний файл, либо новый.
    if let Err(error) = disk::rename(&temporary, path) {
        // Временный файл после неудачной замены не нужен.
        discard_temporary(&temporary);
        // Сообщаем причину отказа вызывающему коду.
        return Err(ReplaceError::Disk(error));
    }
    folder_remembers(path).map_err(ReplaceError::Disk)?;
    // Время записи берётся здесь: это момент, когда файл действительно заменён.
    Ok(SystemTime::now())
}

// Заводим новый временный файл, пишем в него и дожидаемся, пока байты окажутся на диске. Занятое имя — `AlreadyExists`, и
// лежащее под ним не тронуто. Заведённый, но не дописанный убираем сами.
fn write_temporary(
    // Путь временного файла.
    temporary: &Path,
    // Готовое содержимое файла.
    bytes: &[u8],
    // Файл, чьи права он возьмёт: чаще всего тот, на место которого встанет.
    look: Option<&Metadata>,
) -> std::io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    // Пока права прежнего файла не выданы, черновика не видит никто, кроме нас: прежний мог быть закрыт от чужих.
    #[cfg(unix)]
    if look.is_some() {
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    }
    // Создаём временный файл: отсутствие каталога и запрет доступа видны здесь.
    let mut file = disk::File::open_as(&options, disk::Op::Create, temporary)?;
    // Пишем содержимое целиком.
    let written = file.write_all(bytes).and_then(|()| {
        if let Some(look) = look {
            crate::file_look::take_after(&file, look);
        }
        // Сбрасываем данные на диск до замены: иначе замена могла бы открыть пустой файл.
        file.sync_all()
    });
    // Файл закрывается здесь же: дескриптор не должен мешать ни замене, ни уборке.
    drop(file);
    if written.is_err() {
        discard_temporary(temporary);
    }
    written
}

// Убираем временный файл после отказа.
// Отказ удаления основную причину не подменяет: вызывающему коду важно именно она.
fn discard_temporary(temporary: &Path) {
    // Файла может уже не быть: это не ошибка.
    let _ = disk::remove_file(temporary);
}

// Заводит временный файл рядом с целевым, пишет в него и говорит, где он лежит. После неудачи следов не остаётся.
fn write_draft(path: &Path, bytes: &[u8], look: Option<&Metadata>) -> io::Result<PathBuf> {
    // Счётчик различает временные файлы внутри одного процесса.
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    // Начинаем с имени целевого файла: временный файл видно рядом с ним.
    let name = path.file_name().unwrap_or_default();
    loop {
        let nonce = COUNTER.fetch_add(1, Ordering::Relaxed);
        // Номер процесса и счётчик различают живых писателей; имя всё равно может остаться от прежнего падения.
        let ending = format!(".{}.{}.tmp", std::process::id(), nonce);
        let written = with_sibling(name, "", &ending, |name| {
            let temporary = path.with_file_name(name);
            write_temporary(&temporary, bytes, look).map(|()| temporary)
        });
        match written {
            // Занято чужим: берут следующий номер.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            done => return done,
        }
    }
}

#[cfg(test)]
mod claim_tests;

// Тесты безопасной замены: файл заменяется целиком, а временных файлов не остаётся.
#[cfg(test)]
mod tests {
    // Импортируем всё из родительского модуля.
    use super::*;
    // Импортируем временный каталог тестов.
    use crate::test_support::TempDir;

    thread_local! {
        /// Папки, которые этот поток сбросил на диск, и вышло ли.
        pub(super) static SYNCED: std::cell::RefCell<Vec<(PathBuf, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    /// Как бы файл ни положили, вслед за ним на диск уходит и его папка: иначе обрыв питания вернул бы прежний.
    #[cfg(unix)]
    #[test]
    fn the_folder_goes_to_the_disk_with_the_file() {
        let folder = TempDir::new("atomic-folder");
        let (path, other) = (folder.file("one"), folder.file("two"));
        let puts: [&dyn Fn() -> std::io::Result<SystemTime>; 5] = [
            &|| replace(&path, b"1"),
            &|| replace_private(&path, b"2"),
            &|| replace_like(&path, b"3", &path),
            &|| put_new(&other, b"4"),
            &|| {
                fs::remove_file(&other)?;
                claim_and_fill(&other, || write_draft(&other, b"5", None), &|| Ok(()))
            },
        ];
        for put in puts {
            SYNCED.take();
            put().unwrap();
            assert_eq!(SYNCED.take(), [(folder.path().to_owned(), true)]);
        }
    }

    /// Личное видит один хозяин, даже если файл на этом месте был открыт всем.
    #[cfg(unix)]
    #[test]
    fn a_private_file_is_closed_to_others() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = TempDir::new("atomic-private");
        let path = folder.file("answers");
        fs::write(&path, "open").unwrap();
        replace_private(&path, b"closed").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    // Проверяем, что замена меняет содержимое и не оставляет временных файлов рядом.
    #[test]
    fn replace_swaps_content_without_leftovers() {
        // Готовим временный каталог: настоящий каталог пользователя тест не трогает.
        let directory = TempDir::new("atomic-file");
        // Путь файла, который заменяется.
        let path = directory.file("settings.toml");
        // Первая запись создаёт файл.
        replace(&path, b"first").expect("первая запись должна удаться");
        // Читаем содержимое: оно должно совпасть с записанным.
        assert_eq!(
            std::fs::read(&path).expect("файл должен читаться"),
            b"first"
        );
        // Вторая запись заменяет содержимое целиком.
        replace(&path, b"second").expect("замена должна удаться");
        // Читаем содержимое после замены.
        assert_eq!(
            std::fs::read(&path).expect("файл должен читаться"),
            b"second"
        );
        // В каталоге остаётся ровно один файл: временных файлов после замены нет.
        let entries: Vec<_> = std::fs::read_dir(directory.path())
            .expect("каталог должен читаться")
            .map(|entry| entry.expect("запись каталога должна читаться").file_name())
            .collect();
        // Сверяем список файлов с ожиданием.
        assert_eq!(entries, vec![std::ffi::OsString::from("settings.toml")]);
    }

    // Проверяем отказ: запись в несуществующий каталог не создаёт файл и сообщает причину.
    #[test]
    fn replace_reports_missing_directory() {
        // Готовим временный каталог: он нужен как заведомо существующая основа пути.
        let directory = TempDir::new("atomic-file-missing");
        // Целевой путь лежит в каталоге, которого нет.
        let path = directory.path().join("nowhere").join("settings.toml");
        // Замена обязана отказать: каталога нет.
        let error =
            replace(&path, b"data").expect_err("запись в отсутствующий каталог обязана отказать");
        // Вид отказа — «не найдено»: интерфейс скажет об этом словами.
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
        // Целевого файла не появилось.
        assert!(!path.exists());
    }

    /// Что спросили у подставного диска, который берёт имя не длиннее `most` по мерке `length`. Отказывает он так же, как
    /// настоящая система.
    fn asked_of_a_disk(name: &str, length: fn(&OsStr) -> usize, most: usize) -> Vec<OsString> {
        let mut asked = Vec::new();
        let _ = with_sibling(OsStr::new(name), ".", ".lock", |sibling| {
            asked.push(sibling.to_owned());
            match length(sibling) <= most {
                true => Ok(()),
                false => Err(refusal_of_the_system()),
            }
        });
        asked
    }

    /// Отказ, которым настоящая система отвечает на слишком длинное имя.
    fn refusal_of_the_system() -> io::Error {
        let directory = TempDir::new("atomic-refusal");
        fs::File::create(directory.path().join("x".repeat(1000))).unwrap_err()
    }

    fn utf16(name: &OsStr) -> usize {
        name.to_string_lossy().encode_utf16().count()
    }

    /// 123 «Д» с расширением — 255 байт и 132 знака UTF-16. Диск, который считает знаками (NTFS, exFAT, сетевая папка), берёт
    /// замок такого имени целиком, где бы программа ни шла: прежняя сборка заперла именно его. Считающий байты отказывает, и
    /// только тогда имя режут.
    #[test]
    fn a_name_is_cut_only_after_the_system_refused_it() {
        let name = format!("{}.fcreator", "Д".repeat(123));
        let whole = OsString::from(format!(".{name}.lock"));
        assert_eq!(
            asked_of_a_disk(&name, utf16, 255),
            std::slice::from_ref(&whole)
        );
        let asked = asked_of_a_disk(&name, OsStr::len, 255);
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert_eq!(asked[0], whole);
        assert!(asked[1].len() <= LONGEST_NAME && asked[1] != whole);
    }

    /// Всякий другой отказ — не про длину: второго имени не заводят, а причина доходит как есть.
    #[test]
    fn another_refusal_does_not_cut_a_name() {
        let name = "x".repeat(LONGEST_NAME);
        for kind in [
            io::ErrorKind::AlreadyExists,
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::NotFound,
            io::ErrorKind::InvalidInput,
            io::ErrorKind::StorageFull,
        ] {
            let mut asked = 0;
            let told = with_sibling(OsStr::new(&name), ".", ".lock", |_| {
                asked += 1;
                Err::<(), _>(io::Error::from(kind))
            });
            assert_eq!((told.unwrap_err().kind(), asked), (kind, 1));
        }
    }

    /// Не влезающее режут по границе знака и по байтам, даже если знак занимает несколько; два длинных имени с общим началом
    /// получают разных соседей, а короткое имя не меняется вовсе.
    #[test]
    fn a_cut_name_fits_and_stays_itself() {
        let short = sibling_name(OsStr::new("Фильм.fcreator"), ".", ".lock");
        assert_eq!(short, ".Фильм.fcreator.lock");
        for sign in ["Д", "🎬", "x"] {
            let [one, other] = ["one", "other"].map(|end| {
                let name = format!("{}{end}", sign.repeat(260));
                sibling_name(OsStr::new(&name), ".", ".lock")
            });
            assert_ne!(one, other, "{sign}");
            let length = one.len();
            assert!(length <= LONGEST_NAME, "{sign}: {length}");
            // Режут не больше нужного: на лишний знак места уже не осталось.
            assert!(length > LONGEST_NAME - 4, "{sign}: {length}");
            assert!(one.to_str().is_some(), "разрезан знак");
        }
    }

    /// Файл с самым длинным именем записывается и заменяется.
    #[test]
    fn the_longest_name_is_replaced() {
        let directory = TempDir::new("atomic-long");
        let path = directory.path().join("x".repeat(LONGEST_NAME));
        replace(&path, b"first").unwrap();
        replace(&path, b"second").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    /// Имя черновика уже занято чужим файлом: прежним падением или другим компьютером на общей папке. Черновик берёт другой
    /// номер, чужие файлы не переписаны и не убраны — ни после записи, ни после отказа.
    #[test]
    fn a_draft_never_takes_a_file_that_is_already_there() {
        let directory = TempDir::new("atomic-draft-taken");
        let path = directory.file("film.fcreator");
        // Номера раздаёт счётчик процесса; проверки рядом берут из него немного.
        let theirs: Vec<PathBuf> = (0..2000)
            .map(|number| {
                directory.file(&format!(
                    "film.fcreator.{}.{number}.tmp",
                    std::process::id()
                ))
            })
            .collect();
        for place in &theirs {
            fs::write(place, b"theirs").unwrap();
        }
        let untouched = |when: &str| {
            let broken = theirs
                .iter()
                .filter(|place| !fs::read(place).is_ok_and(|bytes| bytes == b"theirs"));
            assert_eq!(broken.count(), 0, "{when}");
        };

        replace(&path, b"first").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first");
        untouched("после записи");

        let refused = replace_if(&path, b"second", || Err(()));
        assert!(matches!(refused, Err(ReplaceError::Refused(()))));
        assert_eq!(fs::read(&path).unwrap(), b"first");
        untouched("после отказа");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2001);
    }

    /// Новый файл занимает только свободное место, а от неудачи следов не остаётся.
    #[test]
    fn a_new_file_never_replaces_another() {
        let directory = TempDir::new("atomic-new");
        let path = directory.file("Warm.cube");
        put_new(&path, b"first").unwrap();
        let taken = put_new(&path, b"second").unwrap_err();
        assert_eq!(taken.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&path).unwrap(), b"first");
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 1);
    }

    /// Имя, под которым уже что-то лежит, черновику не достаётся: это могло быть второе имя готового файла.
    #[test]
    fn a_draft_is_always_a_new_file() {
        let directory = TempDir::new("atomic-draft");
        let (first, _) = new_draft(directory.path()).unwrap();
        let name = first.file_name().unwrap().to_str().unwrap().to_owned();
        let (before, rest) = name.rsplit_once('-').unwrap();
        let number: u64 = rest.trim_end_matches(".part").parse().unwrap();
        // Соседние проверки берут номера из того же счёта, поэтому занимают их с запасом.
        let taken = (number + 1..number + 50).map(|number| format!("{before}-{number}.part"));
        let taken: Vec<_> = taken.map(|name| directory.file(&name)).collect();
        for place in &taken {
            fs::write(place, b"theirs").unwrap();
        }
        let (draft, _) = new_draft(directory.path()).unwrap();
        assert!(!taken.contains(&draft));
        assert!(
            taken
                .iter()
                .all(|place| fs::read(place).unwrap() == b"theirs")
        );
    }

    /// Файл в общей папке: права у него и после записи прежние, и никто из тех, кто с ним работал, доступа не теряет.
    #[cfg(unix)]
    #[test]
    fn a_new_file_has_the_rights_of_the_former() {
        use std::os::unix::fs::PermissionsExt as _;
        let directory = TempDir::new("atomic-rights");
        let path = directory.file("film.fcreator");
        replace(&path, b"first").unwrap();
        for mode in [0o664, 0o600, 0o640] {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            replace(&path, b"second").unwrap();
            let now = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(now, mode, "{now:o}");
        }
    }
}
