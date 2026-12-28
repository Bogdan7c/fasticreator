//! Файл, по которому находят канал: одна строка, его имя.
//!
//! Подделать его некому: он лежит в личной папке пользователя, а редактор держит его открытым так, что ни переписать, ни убрать
//! его нельзя. Система закроет файл и за упавшим редактором, поэтому открытый файл значит «редактор жив».
use crate::name::PipeName;
use std::{
    env, fs,
    fs::{File, OpenOptions},
    io::{self, ErrorKind, Read, Seek, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// `FILE_SHARE_READ`: пока файл открыт, другим можно только читать его.
const OTHERS_MAY_READ: u32 = 1;
/// `ERROR_SHARING_VIOLATION`: файл держит другая программа и так его открыть не даёт.
const HELD_BY_ANOTHER: i32 = 32;

/// Больше в таком файле не бывает: имя короткое, а чужой файл незачем читать целиком.
const LONGEST: u64 = 256;

/// Сколько пробовать взять файл, который не дают. Не настройка: клиент, проверяя, жив ли редактор, занимает его на мгновение, и
/// мгновение же Windows помнит имя убранного файла, а живой редактор держит свой всегда.
const A_GLANCE_TAKES: Duration = Duration::from_millis(200);
const TRIES_EVERY: Duration = Duration::from_millis(5);

/// Чем кончилась попытка занять файл.
#[derive(Debug)]
pub(crate) enum NoSign {
    /// Его держит живой редактор, или по этому имени лежит что-то чужое.
    Taken,
    Io(io::Error),
}

impl From<io::Error> for NoSign {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Занятый файл. Отпустили — его больше нет.
///
/// Отпускать его надо раньше канала: пока файл держат, канал обязан быть своим.
#[derive(Debug)]
pub struct Sign {
    path: PathBuf,
    held: Option<File>,
}

impl Sign {
    pub(crate) fn put(path: &Path, name: &PipeName) -> Result<Self, NoSign> {
        let mut held = take(path)?;
        let line = format!("{name}\n");
        held.rewind()?;
        // Одним обращением, и лишнее отрезают потом: читающий видит прежнее имя или новое, но не половину.
        held.write_all(line.as_bytes())?;
        held.set_len(line.len() as u64)?;
        Ok(Self {
            path: path.to_owned(),
            held: Some(held),
        })
    }
}

impl Drop for Sign {
    fn drop(&mut self) {
        // Открытого Windows не отдаёт никому, и нам тоже.
        self.held = None;
        if let Err(error) = fs::remove_file(&self.path)
            && error.kind() != ErrorKind::NotFound
        {
            // Не беда: неоткрытый файл никого никуда не приведёт.
            eprintln!("Файл {} не убран: {error}", self.path.display());
        }
    }
}

/// Заводит файл или берёт оставшийся от упавшего редактора.
fn take(path: &Path) -> Result<File, NoSign> {
    let give_up = Instant::now() + A_GLANCE_TAKES;
    loop {
        match try_to_take(path) {
            Err(_) if Instant::now() < give_up => thread::sleep(TRIES_EVERY),
            taken => return taken,
        }
    }
}

fn try_to_take(path: &Path) -> Result<File, NoSign> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).share_mode(OTHERS_MAY_READ);
    let is_there = |error: &io::Error| error.kind() == ErrorKind::AlreadyExists || path.exists();
    match options.clone().create_new(true).open(path) {
        Err(error) if is_there(&error) => {}
        made => return Ok(made?),
    }
    let mut held = options.open(path).map_err(|error| {
        // Папка, файл другой программы или файл, который нам не отдают: место занято не нами.
        if is_held_by_another(&error) || error.kind() == ErrorKind::PermissionDenied {
            NoSign::Taken
        } else {
            NoSign::Io(error)
        }
    })?;
    // Чужой файл под этим именем не наш, и писать в него нельзя.
    read_name(&mut held)?.map(|_| held).ok_or(NoSign::Taken)
}

fn is_held_by_another(error: &io::Error) -> bool {
    error.raw_os_error() == Some(HELD_BY_ANOTHER)
}

/// `None` — в файле не имя нашего канала.
fn read_name(file: &mut File) -> io::Result<Option<PipeName>> {
    let mut text = Vec::new();
    file.take(LONGEST).read_to_end(&mut text)?;
    let text = str::from_utf8(&text).ok();
    Ok(text.and_then(|text| PipeName::read(text.trim_end_matches(['\r', '\n']))))
}

/// Имя канала, которое написано в файле. Жив ли редактор, отсюда не видно.
pub(crate) fn name_in(path: &Path) -> io::Result<PipeName> {
    let folder = path.parent().unwrap_or(Path::new("."));
    // Редактор своих файлов снаружи личной папки не кладёт: такой файл положил кто-то другой.
    if !is_personal(folder)? {
        return Err(io::Error::new(
            ErrorKind::PermissionDenied,
            "the file is not in the personal folder of this user",
        ));
    }
    let name = read_name(&mut File::open(path)?)?;
    name.ok_or_else(|| {
        io::Error::new(
            ErrorKind::InvalidData,
            "the file does not name a channel of the editor",
        )
    })
}

/// Держит ли этот файл живой редактор. Упавший оставляет файл, который никто не держит.
pub fn is_held(path: &Path) -> bool {
    // Открыть на запись — не значит писать: содержимое остаётся прежним.
    let opened = OpenOptions::new().write(true).open(path);
    opened.is_err_and(|error| is_held_by_another(&error))
}

/// Лежит ли папка внутри личной: туда Windows пускает только самого пользователя, систему и администраторов.
///
/// Прочитать права произвольной папки без небезопасных вызовов нельзя, поэтому остальным местам не верят, какими бы закрытыми
/// они ни были.
pub(crate) fn is_personal(folder: &Path) -> io::Result<bool> {
    let personal = env::var_os("LOCALAPPDATA").filter(|personal| !personal.is_empty());
    let Some(personal) = personal else {
        return Ok(false);
    };
    // Полный настоящий путь: ссылка из личной папки наружу ведёт наружу.
    let personal = Path::new(&personal).canonicalize()?;
    Ok(folder.canonicalize()?.starts_with(personal))
}
