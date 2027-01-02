//! Отметка «ещё не в проекте»: скрытый сосед записи, `.Voice 3.wav.unplaced`.
//!
//! Постоянное имя файлу дают раньше, чем дубль стоит в сохранённом проекте. Погасни свет между этими двумя мигами — рядом с проектом остался бы обычный файл, о котором никто не знает. Поэтому
//! отметку кладут раньше имени, а убирают последней: когда проект, в файле которого дубль уже лежит, закрывают. Запись с отметкой для поиска такая же незаконченная, как и та, что под
//! рабочим именем: [`look_for_unfinished`](super::look_for_unfinished).
//!
//! Имя сменить не дали, и дубль стоит в проекте под рабочим — отметка ложится и рядом с таким: назвать его брошенным она не мешает, а проект, в котором он стоит, знает только она.
//!
//! Отметку этой программы держит замок, и уходит он вместе с ней, как бы она ни кончилась. Пока замок держат, о записи знают и без отметки: соседнее окно её не предлагает.
use super::{
    draft::confirm_name,
    shelf::{is_named_by_us, is_working},
    unfinished::{Life, Locks, RECENTLY, life_of},
};
use free_place::FileIdentity;
use serde::{Deserialize, Serialize};
use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, Seek as _, SeekFrom, Write as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

const EXTENSION: &str = "unplaced";

/// Что внутри. Сама отметка важнее: пустую, недописанную или чужой версии читают как «проект неизвестен».
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Inside {
    /// Файл проекта, для которого записывали. Откроют другой — по этому пути и видно, стоит ли дубль в своём.
    project: Option<PathBuf>,
}

/// Отметка, которую держит эта программа.
struct Held {
    place: PathBuf,
    /// По нему её узнают и через ссылку. `None` — система о файлах не говорит.
    identity: Option<FileIdentity>,
    /// Какой проект в ней назван.
    project: Option<PathBuf>,
    file: Arc<File>,
}

/// Общий на всю программу список: замок живёт ровно столько, сколько она, и передавать его вместе с дублем через окно и службы значило бы потерять его там, где дубль забыли.
static HELD: Mutex<Vec<Held>> = Mutex::new(Vec::new());

fn held() -> MutexGuard<'static, Vec<Held>> {
    // Под замком только список, диска здесь не ждут.
    HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Отметка этой записи.
fn beside(recording: &Path) -> PathBuf {
    let name = recording.file_name().unwrap_or_default().to_string_lossy();
    recording.with_file_name(format!(".{name}.{EXTENSION}"))
}

/// Запись, о которой говорит эта отметка. `None` — это не отметка.
pub(super) fn recording_of(mark: &Path) -> Option<PathBuf> {
    let name = mark.file_name()?.to_str()?;
    let recording = name.strip_prefix('.')?.strip_suffix(EXTENSION)?;
    let recording = mark.with_file_name(recording.strip_suffix('.')?);
    is_named_by_us(&recording).then_some(recording)
}

/// Кладёт отметку под имя, которого у записи ещё нет, и держит её. Занятое имя — отказ [`io::ErrorKind::AlreadyExists`]: под ним уже ждут другую.
///
/// Возвращается она уже с накопителя: имя, которое дадут следом, не переживёт обрыва питания без неё.
pub(super) fn put(recording: &Path, project: Option<&Path>) -> io::Result<()> {
    let place = beside(recording);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&place)?;
    if !takes_lock(&file) {
        // Сосед ищет брошенное и застал её в тот самый миг, когда она появилась. Осиротевшую уберёт поиск.
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if let Err(error) = write_inside(&file, project) {
        // Имени без неё не дадут, и запись останется под рабочим.
        if let Err(stays) = remove(&place) {
            eprintln!("{} осталась без записи: {stays}", place.display());
        }
        return Err(error);
    }
    confirm_name(&place);
    keep(place, project.map(Path::to_owned), file);
    Ok(())
}

/// Пишет отметку заново. Не поместилось и это — проекта она не назовёт, а запись всё равно предложат. Ошибка — до накопителя не дошла она сама.
fn write_inside(mut file: &File, project: Option<&Path>) -> io::Result<()> {
    let inside = Inside {
        project: project.map(Path::to_owned),
    };
    let written = serde_json::to_vec(&inside).map_err(io::Error::other);
    let written = written.and_then(|inside| {
        file.set_len(0)?;
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&inside)
    });
    if let Err(error) = written {
        eprintln!("Отметка записи голоса не назвала проекта: {error}");
    }
    file.sync_all()
}

fn keep(place: PathBuf, project: Option<PathBuf>, file: File) {
    held().push(Held {
        identity: FileIdentity::of(&file),
        place,
        project,
        file: Arc::new(file),
    });
}

/// Достался ли замок нам. Диск замков не умеет — «да»: держать её тогда нечем.
fn takes_lock(file: &File) -> bool {
    match file.try_lock() {
        Ok(()) => true,
        Err(TryLockError::WouldBlock) => false,
        Err(TryLockError::Error(error)) => {
            eprintln!("Отметка записи голоса не заперта: {error}");
            true
        }
    }
}

/// Запись стоит в открытом проекте: её отметка теперь у этой программы, и соседнее окно запись не предложит и не уберёт. Держит её другая живая программа — пусть держит. Ходит на диск.
pub fn takes_over(recording: &Path) {
    let is_nameless = is_working(recording) && matches!(is_marked(recording), Ok(false));
    let taken = match is_nameless {
        // Самой записи нет — и отмечать нечего.
        true if !recording.exists() => Ok(()),
        true => put(recording, None),
        false => adopt(recording).map(drop),
    };
    if let Err(error) = taken {
        eprintln!("Отметка осталась ничьей: {}: {error}", recording.display());
    }
}

/// Держит ли эту отметку сама эта программа. Ходит на диск.
fn is_held(place: &Path) -> bool {
    let identity = FileIdentity::at(place);
    held().iter().any(|own| is_it(own, place, identity))
}

fn is_it(own: &Held, place: &Path, identity: Option<FileIdentity>) -> bool {
    match own.identity {
        Some(known) => identity == Some(known),
        None => own.place == place,
    }
}

/// Берётся за брошенную отметку: с этого мига запись у этой программы. `false` — её держат, хотя бы и мы сами, или отметки нет.
pub(super) fn adopt(recording: &Path) -> io::Result<bool> {
    let place = beside(recording);
    if is_held(&place) {
        return Ok(false);
    }
    // Проект в ней ещё назовут: возвращённую запись сохранят там, где её вернули.
    let file = match OpenOptions::new().read(true).write(true).open(&place) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        file => file?,
    };
    let is_ours = life_of(&file, Locks::OF_MARKS)? == Life::Over;
    if is_ours {
        keep(place, project_of(recording), file);
    }
    Ok(is_ours)
}

/// Дубль теперь лежит в файле этого проекта. Записывали его, когда файла ещё не было, или проект переехал в другой: упади программа сейчас, и следующий запуск спросил бы о записи, которая уже сохранена.
/// Чужих отметок не трогает, а брошенную берёт себе: [`takes_over`].
pub fn belongs_to(recording: &Path, project: &Path) {
    takes_over(recording);
    let place = beside(recording);
    let identity = FileIdentity::at(&place);
    let is_told = |own: &Held| own.project.as_deref() == Some(project);
    let untold = {
        let mut held = held();
        let own = held.iter_mut().find(|own| is_it(own, &place, identity));
        own.filter(|own| !is_told(own)).map(|own| {
            own.project = Some(project.to_owned());
            Arc::clone(&own.file)
        })
    };
    let Some(file) = untold else {
        return;
    };
    // Оборвётся посередине — проект в ней не назван, и о записи спросят: это не потеря.
    if let Err(error) = write_inside(&file, Some(project)) {
        eprintln!("{} не подтверждена: {error}", place.display());
    }
}

/// Жива ли программа, которая кладёт эту запись в проект.
pub(super) fn life_at(mark: &Path, locks: Locks) -> io::Result<Life> {
    if locks == Locks::OF_MARKS && is_held(mark) {
        return Ok(Life::Goes);
    }
    life_of(&File::open(mark)?, locks)
}

/// Держит ли запись хоть какая-нибудь живая программа, хотя бы и мы сами. Отметки нет — никакая.
pub(super) fn is_kept_alive(recording: &Path, locks: Locks) -> io::Result<bool> {
    match life_at(&beside(recording), locks) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        life => Ok(life? != Life::Over),
    }
}

/// Держит ли запись другая живая программа. Отметки нет — не держит никто.
pub(super) fn is_held_elsewhere(recording: &Path) -> io::Result<bool> {
    let place = beside(recording);
    match File::open(&place) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        file => {
            let file = file?;
            Ok(!is_held(&place) && life_of(&file, Locks::OF_MARKS)? != Life::Over)
        }
    }
}

/// Запись взяли, а с ней ничего не вышло: она снова брошенная.
pub(super) fn lets_go(recording: &Path) {
    let place = beside(recording);
    let identity = FileIdentity::at(&place);
    held().retain(|own| !is_it(own, &place, identity));
}

/// Ждёт ли ещё запись проекта. Не узнали — «да»: спросить о ней лишний раз не страшно. Ходит на диск.
pub fn is_unplaced(recording: &Path) -> bool {
    is_marked(recording).unwrap_or(true)
}

/// Стоит ли у записи отметка, чья бы она ни была.
pub(super) fn is_marked(recording: &Path) -> io::Result<bool> {
    beside(recording).try_exists()
}

/// Файл проекта, для которого записывали. `None` — отметки нет, или проекта она не знает. Ходит на диск.
pub fn project_of(recording: &Path) -> Option<PathBuf> {
    let inside = std::fs::read(beside(recording)).ok()?;
    let inside: Inside = serde_json::from_slice(&inside).ok()?;
    inside.project
}

/// Убирает отметку. Нет её — и хорошо. Чужую, которую ещё держат, не трогает: о записи заботится кто-то другой.
pub(super) fn take_off(recording: &Path) -> io::Result<()> {
    let place = beside(recording);
    let identity = FileIdentity::at(&place);
    let own = {
        let mut held = held();
        let at = held.iter().position(|own| is_it(own, &place, identity));
        at.map(|at| held.swap_remove(at))
    };
    // Держат её до самого конца: отпусти раньше — и соседнее окно успело бы предложить запись.
    if let Some(own) = own {
        return remove(&place).inspect_err(|_| held().push(own));
    }
    let file = match File::open(&place) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        file => file?,
    };
    match life_of(&file, Locks::OF_MARKS)? {
        Life::Over => remove(&place),
        Life::Goes | Life::Unclear(_) => Err(io::ErrorKind::ResourceBusy.into()),
    }
}

fn remove(place: &Path) -> io::Result<()> {
    match std::fs::remove_file(place) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        removed => removed,
    }
}

/// Отметка без записи: имя ей дать не успели, или файл убрал человек. Свежую не трогают: его, может быть, дают прямо сейчас.
pub(super) fn clear_orphan(mark: &Path) {
    let is_old = std::fs::metadata(mark)
        .and_then(|about| about.modified())
        .is_ok_and(|at| at.elapsed().is_ok_and(|passed| passed > RECENTLY));
    let Some(recording) = recording_of(mark).filter(|_| is_old) else {
        return;
    };
    // Замок и запись смотрят ещё раз, вплотную к удалению.
    if !matches!(recording.try_exists(), Ok(false)) {
        return;
    }
    if let Err(error) = take_off(&recording) {
        eprintln!("Отметка без записи осталась: {}: {error}", mark.display());
    }
}

/// Дубль стоит в проекте, который лежит на диске, или человек решил его судьбу сам: следующему запуску предлагать нечего. Доказывает это тот, кто зовёт. Ходит на диск.
pub fn is_settled(recording: &Path) {
    if let Err(error) = take_off(recording) {
        // Следующий запуск увидит дубль в проекте и уберёт её сам.
        eprintln!("Отметка записи осталась: {}: {error}", recording.display());
    }
}

/// Проверкам: программа, которая держала отметки в этой папке, упала.
#[cfg(any(test, feature = "test-support"))]
pub fn holder_dies(folder: &Path) {
    held().retain(|own| own.place.parent() != Some(folder));
}
