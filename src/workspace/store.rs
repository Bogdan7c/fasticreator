//! Файл настроек: где лежит, как читается и как в нём меняют один ключ, не трогая остального.
//!
//! Файл — TOML, и правит его человек. Поэтому программа не переписывает его целиком, а накладывает свои перемены на то, что
//! лежит в нём сейчас ([`patch`](super::patch)): комментарии, незнакомые ключи и чужие правки остаются на месте. Прочитанное
//! разбирают по ключам: негодное значение одного не отменяет остальных. А файл, который не разобрать вовсе или который записала
//! более новая программа, не трогают.
use super::{
    WindowMemory, WorkspaceSettings,
    patch::{self, Changes},
    registry::{self, Key, Setting},
};
use crate::{
    atomic_file::{self, ReplaceError},
    personal_home::{self, Home},
    preferences::tree::{at, put, settings_of, tree_of},
};
use document::{
    file_lock::{FileLock, NoLock},
    file_stamp::FileStamp,
};
use serde::Serialize;
use serde_json::Value;
use std::{
    fs,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

// Имя файла настроек рабочего пространства.
pub const FILE_NAME: &str = "workspace.toml";

/// Версия формата. Чужая отвергается, а не читается наугад.
///
/// Версия 2: размер панели хранится, только если человек сам двигал кромку. В версии 1 хранились фиксированные пиксели, которые
/// не отличить от «не менял».
pub const FORMAT_VERSION: u32 = 2;
/// Версия с фиксированными размерами панелей: размеры из неё не берут, остальное — как есть.
pub(super) const PIXEL_SIZES_VERSION: u32 = 1;

/// Почему настройки не прочитаны или не записаны. Слова к этому подбирает окно.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkspaceError {
    /// Системной папки настроек нет: сохранять некуда.
    NoLocation,
    /// Файл не прочитать: нет доступа или на его месте папка.
    Read { path: PathBuf, kind: ErrorKind },
    /// Текст файла не разобрать. Строка и столбец — место повреждения.
    Malformed {
        line: usize,
        column: usize,
        message: String,
    },
    /// Файл записан другой, более новой программой.
    UnsupportedVersion { found: u32, supported: u32 },
    /// Файл прочитан, но часть ключей пропущена: незнакомые и те, чьи значения невозможны. В файле они остались как были.
    Skipped {
        unknown: Vec<String>,
        impossible: Vec<String>,
    },
    /// На месте файла ссылка, а на том её конце ничего нет: диск не подключён или папку переставили. Файлом её не подменяют.
    LinkLeadsNowhere { path: PathBuf, to: PathBuf },
    /// Запись не удалась: папка недоступна, места нет, файл слишком долго держит другая программа.
    Write { path: PathBuf, kind: ErrorKind },
}

impl WorkspaceError {
    /// Можно ли работать с файлом дальше: пропущенные ключи этому не мешают.
    pub const fn is_about_keys(&self) -> bool {
        matches!(self, Self::Skipped { .. })
    }
}

/// Что лежит в файле.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contents {
    pub settings: WorkspaceSettings,
    pub memory: WindowMemory,
    /// Какие ключи пропустили.
    pub skipped: Option<WorkspaceError>,
    /// Всё написанное как есть, вместе с незнакомым.
    pub(super) written: Value,
}

impl Contents {
    /// Было ли у этого ключа значение, которого у него не бывает.
    pub(super) fn is_impossible(&self, key: &Key) -> bool {
        match &self.skipped {
            Some(WorkspaceError::Skipped { impossible, .. }) => {
                impossible.contains(&key.to_string())
            }
            _ => false,
        }
    }
}

/// Чем кончилось чтение. Файла нет или он не принят — работа идёт на исходных значениях.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Loaded {
    pub contents: Contents,
    /// Почему файл не принят или что в нём пропущено. Обычный первый запуск ни на что не жалуется.
    pub trouble: Option<WorkspaceError>,
    pub(super) stamp: Option<FileStamp>,
}

/// Место файла настроек.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceStore {
    place: Place,
    /// Файл прежнего имени программы: читают, пока нет нового, и никогда не пишут.
    legacy_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    File(PathBuf),
    /// Системной папки настроек нет: об этом надо сказать, как только понадобится записать.
    Nowhere,
    /// Проверке файл не нужен: настройки живут в памяти, и жаловаться не на что.
    #[cfg(test)]
    InMemory,
}

impl WorkspaceStore {
    /// Место в системной папке настроек.
    pub fn from_system() -> Self {
        let nowhere = Self {
            place: Place::Nowhere,
            legacy_path: None,
        };
        Home::Settings
            .shared()
            .map_or(nowhere, Self::in_config_directory)
    }

    /// То же место внутри `base`: проверки называют свою папку.
    pub(super) fn in_config_directory(base: PathBuf) -> Self {
        Self {
            place: Place::File(personal_home::within(&base).join(FILE_NAME)),
            legacy_path: Some(base.join("opencut").join(FILE_NAME)),
        }
    }

    /// Названный файл: так проверки и `--workspace` не трогают настроек человека.
    pub fn at(path: PathBuf) -> Self {
        Self {
            place: Place::File(path),
            legacy_path: None,
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            place: Place::InMemory,
            legacy_path: None,
        }
    }

    pub(super) fn path(&self) -> Option<&Path> {
        match &self.place {
            Place::File(path) => Some(path),
            _ => None,
        }
    }

    /// Папка настроек: рядом лежат и другие файлы рабочего места.
    pub fn folder(&self) -> Option<PathBuf> {
        self.path()?.parent().map(PathBuf::from)
    }

    pub fn load(&self) -> Loaded {
        let Some(path) = self.path() else {
            return Loaded::default();
        };
        // К файлу прежнего имени ведёт только отсутствие нового. Нет доступа или файл повреждён — это беда, о которой говорят, а
        // не повод молча взять старое.
        // Приметы раньше чтения: записали файл посередине — при следующем взгляде он покажется новым, а не прочитанным.
        let stamp = self.stamp();
        let mut read_path = path;
        let mut text = fs::read_to_string(path);
        if is_missing(&text)
            && let Err(trouble) = real_place(path)
        {
            return Loaded {
                trouble: Some(trouble),
                ..Loaded::default()
            };
        }
        if is_missing(&text)
            && let Some(legacy) = &self.legacy_path
        {
            read_path = legacy;
            text = fs::read_to_string(legacy);
        }
        let read = match text {
            Ok(text) => read_text(&text),
            Err(error) if error.kind() == ErrorKind::NotFound => return Loaded::default(),
            Err(error) => Err(WorkspaceError::Read {
                path: read_path.to_owned(),
                kind: error.kind(),
            }),
        };
        match read {
            Ok(contents) => Loaded {
                trouble: contents.skipped.clone(),
                contents,
                stamp,
            },
            Err(trouble) => Loaded {
                trouble: Some(trouble),
                stamp,
                ..Loaded::default()
            },
        }
    }

    /// Приметы файла сейчас. `None` — файла нет.
    pub(super) fn stamp(&self) -> Option<FileStamp> {
        FileStamp::at(self.path()?)
    }

    /// Накладывает перемены на то, что лежит в файле сейчас. Пишут по очереди: пока идёт одна запись, другая программа ждёт, а
    /// потом читает уже новое. Файла нет — собирают новый: `whole` отдаёт всё, что в нём обязано быть. `seen` — что в файле стояло, когда
    /// его видели в последний раз.
    pub(super) fn change(
        &self,
        changes: &Changes,
        seen: &Value,
        whole: impl Fn() -> Changes,
    ) -> Result<Written, WorkspaceError> {
        let path = match &self.place {
            Place::File(path) => path,
            Place::Nowhere => return Err(WorkspaceError::NoLocation),
            #[cfg(test)]
            Place::InMemory => return Ok(Written::default()),
        };
        // Настройки держат и ссылкой в свою папку с настройками: ссылка должна остаться ссылкой.
        let real = real_place(path)?;
        let failed = |error: &io::Error| WorkspaceError::Write {
            path: path.clone(),
            kind: error.kind(),
        };
        if let Some(folder) = real.parent() {
            fs::create_dir_all(folder).map_err(|error| failed(&error))?;
        }
        let _turn = take_turn(&real).map_err(|error| failed(&error))?;
        for _ in 0..MOST_TRIES {
            let before = FileStamp::at(&real);
            let (text, found) = match fs::read_to_string(&real) {
                Ok(text) => {
                    let found = read_text(&text)?;
                    (text, Some(found))
                }
                Err(error) if error.kind() == ErrorKind::NotFound => (String::new(), None),
                Err(error) => {
                    return Err(WorkspaceError::Read {
                        path: path.clone(),
                        kind: error.kind(),
                    });
                }
            };
            let changes = match &found {
                Some(found) => {
                    let mut changes = changes.clone();
                    changes.retain(|key, change| change.is_about(key, seen, &found.written));
                    changes
                }
                // Перемены новее всего остального.
                None => whole().into_iter().chain(changes.clone()).collect(),
            };
            let text = patch::patched(&text, &changes)?;
            // Редактор текста замков не знает: сохранили в нём, пока мы считали, — накладываем заново, уже на его работу. Сверяют
            // вплотную к переименованию, как и файл проекта: незаметной остаётся только запись между двумя соседними вызовами.
            let is_same = || {
                let is_same = FileStamp::at(&real) == before;
                is_same.then_some(()).ok_or(())
            };
            match atomic_file::replace_if(&real, text.as_bytes(), is_same) {
                Ok(_) => {
                    return Ok(Written {
                        found,
                        // Собрали мы его из разобранного, и прочтётся он так же.
                        now: read_text(&text)?.written,
                        stamp: self.stamp(),
                    });
                }
                Err(ReplaceError::Refused(())) => {}
                Err(ReplaceError::Disk(error)) => return Err(failed(&error)),
            }
        }
        Err(failed(&ErrorKind::ResourceBusy.into()))
    }
}

/// Файл записан.
#[derive(Debug, Default)]
pub(super) struct Written {
    /// Что лежало в нём до этого: там могли быть чужие перемены. `None` — файла не было.
    pub found: Option<Contents>,
    /// Что лежит теперь.
    pub now: Value,
    pub stamp: Option<FileStamp>,
}

/// Столько раз подряд файл успевал сменить кто-то другой. Не настройка: дальше ждут следующего раза.
const MOST_TRIES: usize = 8;
/// Сколько ждать другую программу. Не настройка: замок держат, пока пишут один маленький файл.
const OTHERS_FINISH_WITHIN: Duration = Duration::from_secs(3);
/// Как часто пробовать снова: замок с крайним сроком ждать не умеет.
const TRIES_EVERY: Duration = Duration::from_millis(5);

/// Очередь на запись. `None` — замков в этой папке не бывает: тогда хватает сверки перед самой заменой.
fn take_turn(path: &Path) -> io::Result<Option<FileLock>> {
    let until = Instant::now() + OTHERS_FINISH_WITHIN;
    loop {
        match FileLock::take(path) {
            Ok(lock) => return Ok(Some(lock)),
            Err(NoLock::Unavailable(_)) => return Ok(None),
            Err(NoLock::Taken | NoLock::Unreadable) if Instant::now() < until => {
                std::thread::sleep(TRIES_EVERY);
            }
            Err(NoLock::Taken) => return Err(ErrorKind::ResourceBusy.into()),
            Err(NoLock::Unreadable) => return Err(ErrorKind::PermissionDenied.into()),
        }
    }
}

/// Файл, на который указывает этот путь. Нет ещё никакого — им станет сам путь.
fn real_place(path: &Path) -> Result<PathBuf, WorkspaceError> {
    match fs::canonicalize(path) {
        Ok(real) => Ok(real),
        Err(error) if error.kind() == ErrorKind::NotFound => match fs::read_link(path) {
            Ok(to) => Err(WorkspaceError::LinkLeadsNowhere {
                path: path.to_owned(),
                to,
            }),
            Err(_) => Ok(path.to_owned()),
        },
        Err(error) => Err(WorkspaceError::Write {
            path: path.to_owned(),
            kind: error.kind(),
        }),
    }
}

fn is_missing(text: &io::Result<String>) -> bool {
    matches!(text, Err(error) if error.kind() == ErrorKind::NotFound)
}

/// Разбирает текст файла.
pub(super) fn read_text(text: &str) -> Result<Contents, WorkspaceError> {
    let mut file: toml::Table = toml::from_str(text).map_err(|error| {
        let (line, column) = place_in(text, error.span());
        WorkspaceError::Malformed {
            line,
            column,
            message: error.message().to_owned(),
        }
    })?;
    if file.is_empty() {
        // Пустой файл или одни комментарии: настроек в нём ещё нет, и писать в него можно.
        return Ok(Contents::default());
    }
    // По версии узнают, что файл вообще наш: чужой TOML, названный по ошибке, переписывать нельзя.
    let version = file
        .remove(VERSION)
        .and_then(|version| version.as_integer());
    let version = version.ok_or_else(|| WorkspaceError::Malformed {
        line: 1,
        column: 1,
        message: "missing field `version`".to_owned(),
    })?;
    let version = u32::try_from(version).unwrap_or(u32::MAX);
    match version {
        FORMAT_VERSION => {}
        PIXEL_SIZES_VERSION => patch::PIXEL_SIZES.iter().for_each(|name| {
            file.remove(*name);
        }),
        found => {
            return Err(WorkspaceError::UnsupportedVersion {
                found,
                supported: FORMAT_VERSION,
            });
        }
    }
    Ok(Reading::of(&file).contents())
}

pub(super) const VERSION: &str = "version";

/// Превращает место ошибки в строку и столбец. Без места называют начало файла.
fn place_in(text: &str, span: Option<std::ops::Range<usize>>) -> (usize, usize) {
    let before = span.and_then(|span| text.get(..span.start)).unwrap_or("");
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
    (line, column)
}

/// Разбор файла по ключам.
struct Reading {
    file: Value,
    impossible: Vec<String>,
}

impl Reading {
    fn of(file: &toml::Table) -> Self {
        Self {
            file: serde_json::to_value(file).unwrap_or_default(),
            impossible: Vec::new(),
        }
    }

    fn contents(mut self) -> Contents {
        let settings = self.overlay::<WorkspaceSettings>(registry::settings());
        let mut memory = self.overlay::<WindowMemory>(registry::memory());
        let sizes = memory.drop_impossible_sizes();
        self.impossible.extend(sizes.into_iter().map(str::to_owned));
        let mut unknown = Vec::new();
        find_unknown(&self.file, &Key::default(), &mut unknown);
        let is_whole = unknown.is_empty() && self.impossible.is_empty();
        let impossible = self.impossible;
        Contents {
            settings,
            memory,
            written: self.file,
            skipped: (!is_whole).then_some(WorkspaceError::Skipped {
                unknown,
                impossible,
            }),
        }
    }

    /// Кладёт написанное поверх исходного, ключ за ключом. Негодное пропускает и запоминает его имя.
    fn overlay<T>(&mut self, all: &[Setting]) -> T
    where
        T: Serialize + serde::de::DeserializeOwned + Default,
    {
        let mut tree = tree_of(&T::default());
        for setting in all {
            let Some(written) = at(&self.file, &setting.key.0) else {
                continue;
            };
            let value = setting.held(written.clone());
            if setting.field.accepts(&value) {
                put(&mut tree, &setting.key.0, value);
            } else if setting.is_closed() && value.is_object() {
                let (value, impossible) = as_much_as_fits(setting, &value);
                put(&mut tree, &setting.key.0, value);
                self.impossible.extend(impossible);
            } else {
                self.impossible.push(setting.key.to_string());
            }
        }
        // Каждое значение уже примерили к его полю.
        settings_of(&tree).unwrap_or_default()
    }
}

/// Закрытый раздел проверяют целиком, но и в нём одна опечатка не должна отменять остального: ключи кладут по одному, и каждый
/// либо подошёл, либо пропущен.
fn as_much_as_fits(setting: &Setting, written: &Value) -> (Value, Vec<String>) {
    let mut leaves = Vec::new();
    leaves_of(written, &Key::default(), &mut leaves);
    let mut fitting = Value::Object(Default::default());
    let mut impossible = Vec::new();
    for (key, value) in leaves {
        let mut tried = fitting.clone();
        put(&mut tried, &key.0, value);
        if setting.field.accepts(&tried) {
            fitting = tried;
        } else {
            impossible.push(format!("{}.{key}", setting.key));
        }
    }
    (fitting, impossible)
}

/// Всё, что лежит в таблице и в таблицах внутри неё, по одному.
pub(super) fn leaves_of(table: &Value, within: &Key, leaves: &mut Vec<(Key, Value)>) {
    match table {
        Value::Object(fields) => {
            for (name, value) in fields {
                leaves_of(value, &within.with(name), leaves);
            }
        }
        value => leaves.push((within.clone(), value.clone())),
    }
}

/// Ключи файла, о которых реестр не знает.
fn find_unknown(table: &Value, within: &Key, unknown: &mut Vec<String>) {
    let all = || registry::settings().iter().chain(registry::memory());
    for (name, value) in table.as_object().into_iter().flatten() {
        let key = within.with(name);
        if all().any(|setting| setting.key == key) {
            continue;
        }
        let is_section = all().any(|setting| setting.key.0.starts_with(&key.0));
        if is_section && value.is_object() {
            find_unknown(value, &key, unknown);
        } else {
            unknown.push(key.to_string());
        }
    }
}
