//! Пометка «это копия» и начало файла проекта: по нему копию узнают, не читая самого проекта.
//!
//! Копия — обычный проект, и открыть её можно без нас. А чтобы следующий запуск отличил её от проекта, который человек сохранил сам, в ней сказано: я копия, лежу здесь,
//! жил этот проект там. Место названо нарочно: файл, который скопировали или унесли руками, копией быть перестаёт, и ни спрашивать о нём, ни убирать его никто не станет. А
//! сохраняя проект, пометки не пишут вовсе.
use super::{
    FilePrint, LoadError, PreparedFile, ProjectRecord, WriteError,
    marks::{WorkMark, WorkMarks},
    own_file::real_place,
    read::read_record,
};
use crate::disk::{self, Metadata};
use serde::{
    Deserialize, Deserializer as _, Serialize,
    de::{Error as _, IgnoredAny, MapAccess, Visitor},
};
use std::{
    fmt,
    io::{BufReader, ErrorKind},
    ops::Range,
    path::{Path, PathBuf},
};

/// Имена полей в файле проекта.
const MARKS: &str = "marks";
const COPY: &str = "copy";
/// Поле, с которого начинается сам проект: всё, что узнают о копии, лежит раньше него.
const PROJECT: &str = "project";

/// Место, которого ещё не назвали: копию собирают раньше, чем находят ей имя. Длина у него та же, что у любого другого места.
const NOWHERE: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// Пометка «это копия».
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyLabel {
    /// Отпечаток пути, а не он сам: путь бывает и таким, какого текстом не записать.
    at: String,
    /// Файл, в котором проект жил или куда его собирались записать.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    former: Option<PathBuf>,
}

impl CopyLabel {
    /// Здесь ли эта копия лежит. Путь — раскрытый: так его и записали.
    pub fn is_at(&self, real: &Path) -> bool {
        self.at == print_of(real)
    }

    pub fn into_former(self) -> Option<PathBuf> {
        self.former
    }
}

fn print_of(real: &Path) -> String {
    FilePrint::of(real.as_os_str().as_encoded_bytes()).to_string()
}

/// Копия, собранная в памяти. Места ей ещё не нашли: у большого проекта собирают её дольше, чем диск ищет свободное имя.
#[derive(Debug, Clone)]
pub struct PreparedCopy {
    text: PreparedFile,
    /// Где в тексте сказано, где она лежит.
    place: Range<usize>,
}

impl PreparedCopy {
    /// `former` — файл, с которым проект связывает человек.
    pub fn of(record: ProjectRecord<'_>, former: Option<&Path>) -> Result<Self, WriteError> {
        let label = CopyLabel {
            at: NOWHERE.to_owned(),
            // Имя, которого не записать текстом, подсказать потом не выйдет. Сама копия от этого не хуже.
            former: former
                .filter(|path| path.to_str().is_some())
                .map(Path::to_owned),
        };
        let text = PreparedFile::of(record.as_copy(&label))?;
        // Раньше этого места столько нулей подряд не бывает: там версия, вид окна и отметки работы.
        let mut places = text.bytes().windows(NOWHERE.len());
        let start = places.position(|found| found == NOWHERE.as_bytes());
        let start = start.ok_or_else(|| WriteError::NotSerializable {
            message: "the copy does not name its place".to_owned(),
        })?;
        let place = start..start + NOWHERE.len();
        Ok(Self { text, place })
    }

    /// Она же, готовая лечь сюда.
    pub fn laid_at(&self, real: &Path) -> PreparedFile {
        self.text
            .with(self.place.clone(), print_of(real).as_bytes())
    }
}

/// Начало файла проекта: какая работа в нём лежит и не копия ли это. Самого проекта здесь нет.
#[derive(Debug, Default)]
pub struct Head {
    pub marks: WorkMarks,
    copy: Option<CopyLabel>,
}

/// Почему начало файла не прочлось. Ни одна из причин не значит «это не копия».
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unread {
    /// Файла нет.
    Gone,
    /// Он пуст: место заняли, а сам файл ещё не лёг или уже не ляжет.
    Blank,
    /// Диск его не отдал.
    Refused(ErrorKind),
    /// Он оборван или это вовсе не проект.
    Damaged,
}

impl Head {
    /// Читает первые строки файла, сколько бы он ни весил.
    pub fn read(path: &Path) -> Result<Self, Unread> {
        let file = disk::File::open(path).map_err(|error| match error.kind() {
            ErrorKind::NotFound => Unread::Gone,
            kind => Unread::Refused(kind),
        })?;
        // Размер спрашивают у того же файла, который читают: под его именем мог уже лечь настоящий.
        let is_blank = |file: &Metadata| file.is_file() && file.len() == 0;
        if file.metadata().as_ref().is_ok_and(is_blank) {
            return Err(Unread::Blank);
        }
        let mut reader = serde_json::Deserializer::from_reader(BufReader::new(file));
        let (mut found, mut is_read) = (Self::default(), false);
        // До конца не дочитывают нарочно, и разбор на этом обрывается: ответ уже в руках.
        let ended = reader.deserialize_map(Top(&mut found, &mut is_read));
        match ended {
            _ if is_read => Ok(found),
            Err(error) => Err(error
                .io_error_kind()
                .map_or(Unread::Damaged, Unread::Refused)),
            Ok(()) => Err(Unread::Damaged),
        }
    }

    /// То же для того, кому непрочитанное — всё равно что пустое: он от этого только осторожнее.
    pub fn of(path: &Path) -> Self {
        Self::read(path).unwrap_or_default()
    }

    /// Пометка «это копия», где бы она ни лежала.
    pub const fn label(&self) -> Option<&CopyLabel> {
        self.copy.as_ref()
    }

    /// Она же, если сказано в ней об этом самом месте: копия лежит там, где её положили. Спрашивает диск, куда ведёт путь.
    pub fn label_at(&self, path: &Path) -> Option<&CopyLabel> {
        self.label().filter(|label| label.is_at(&real_place(path)))
    }
}

/// Читает файл до самого проекта.
struct Top<'a>(
    &'a mut Head,
    /// Дошли ли до самого проекта или до конца файла.
    &'a mut bool,
);

impl<'de> Visitor<'de> for Top<'_> {
    type Value = ();

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a project file")
    }

    fn visit_map<Map: MapAccess<'de>>(self, mut map: Map) -> Result<(), Map::Error> {
        while let Some(name) = map.next_key::<String>()? {
            match name.as_str() {
                MARKS => self.0.marks = map.next_value()?,
                COPY => self.0.copy = map.next_value()?,
                PROJECT => {
                    *self.1 = true;
                    return Err(Map::Error::custom("the rest is not needed"));
                }
                _ => _ = map.next_value::<IgnoredAny>()?,
            }
        }
        *self.1 = true;
        Ok(())
    }
}

/// Читается ли проект до конца. По началу этого не узнать: оно бывает цело и у испорченного.
pub fn reads_whole(path: &Path) -> Result<(), LoadError> {
    read_record(path).map(drop)
}

/// Что файл проекта говорит о чужой работе.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSays {
    /// Вся она здесь.
    Holds,
    /// Здесь её нет: в файле другое, он испорчен или его нет вовсе.
    DoesNot,
    /// Файл есть, а диск его не отдал.
    Unread,
}

/// Лежит ли в этом файле проекта вся работа до `mark`. Отметке верят, только когда и сам проект за ней читается: копию ради испорченного файла прятать
/// нельзя. Сама копия файлом проекта не бывает, даже если путь к ней среди файлов и назвали: иначе она покрывала бы сама себя, и её убрали бы как лишнюю.
pub fn file_says(path: &Path, mark: &WorkMark) -> FileSays {
    let head = match Head::read(path) {
        Ok(head) => head,
        Err(Unread::Refused(_)) => return FileSays::Unread,
        Err(Unread::Gone | Unread::Blank | Unread::Damaged) => return FileSays::DoesNot,
    };
    if !head.marks.cover(mark) || head.label().is_some() {
        return FileSays::DoesNot;
    }
    match read_record(path) {
        Ok((decoded, _)) if decoded.marks.cover(mark) => FileSays::Holds,
        Err(LoadError::Read { kind, .. }) if kind != ErrorKind::NotFound => FileSays::Unread,
        Ok(_) | Err(_) => FileSays::DoesNot,
    }
}

/// То же для того, кому хватает «да» и всего остального.
pub fn file_covers(path: &Path, mark: &WorkMark) -> bool {
    file_says(path, mark) == FileSays::Holds
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{identity::ProjectId, project::Project, settings::ProjectSettings},
        project_file::{AtomicProjectWriter, Opening, encode, load_document, save_document},
        test_support::TempDir,
    };
    use std::fs;

    fn marks() -> WorkMarks {
        WorkMarks::none().continued(WorkMark {
            opening: Opening::new(ProjectId::from_random(7)),
            work: 4,
            choices: 0,
        })
    }

    fn copy_at(path: &Path, former: Option<&Path>) -> Vec<u8> {
        let film = Project::new(ProjectSettings::default());
        let marks = marks();
        let record = ProjectRecord::of_project(&film, None).marked(&marks);
        let copy = PreparedCopy::of(record, former).unwrap();
        copy.laid_at(&real_place(path)).bytes().to_owned()
    }

    /// Копию узнают там, где её положили. Скопировали её файловым менеджером или сохранили как проект — это обычный проект.
    #[test]
    fn a_copy_is_a_copy_only_in_its_own_place() {
        let folder = TempDir::new("copy-label");
        let [path, by_hand, film] =
            ["one.fcreator", "two.fcreator", "film.fcreator"].map(|name| folder.file(name));
        fs::write(&path, copy_at(&path, Some(&film))).unwrap();
        fs::copy(&path, &by_hand).unwrap();
        let head = Head::of(&path);
        assert_eq!(head.marks, marks());
        let label = head.label_at(&path).unwrap();
        assert_eq!(label.clone().into_former().as_deref(), Some(&*film));
        assert!(Head::of(&by_hand).label_at(&by_hand).is_none());

        let loaded = load_document(&path).unwrap();
        assert!(loaded.copy.unwrap().is_at(&real_place(&path)));
        let marks = loaded.marks;
        let record = ProjectRecord::of_project(&loaded.document, None).marked(&marks);
        save_document(record, &path, &AtomicProjectWriter::new()).unwrap();
        let head = Head::of(&path);
        assert!(head.label_at(&path).is_none(), "сохранили поверх неё");
        assert_eq!(head.marks, marks);
    }

    /// Сам проект при этом не читают: оборвано на нём или испорчено дальше — начало прежнее.
    #[test]
    fn the_head_is_read_without_the_project() {
        let folder = TempDir::new("copy-head");
        let path = folder.file("one.fcreator");
        let mut text = copy_at(&path, None);
        let project = br#""project""#;
        let at = text.windows(project.len()).position(|own| own == project);
        text.truncate(at.unwrap() + project.len() + 1);
        fs::write(&path, &text).unwrap();
        assert!(Head::of(&path).label_at(&path).is_some());
        assert!(load_document(&path).is_err());
        assert!(!file_covers(&path, &marks().own().unwrap()));
        assert!(Head::of(&folder.file("no such")).marks.is_empty());
    }

    /// Оборванный файл и чужой файл — это не «пометки нет»: что в них было, неизвестно.
    #[test]
    fn an_unread_head_is_not_an_empty_one() {
        let folder = TempDir::new("copy-unread-head");
        let path = folder.file("one.fcreator");
        assert_eq!(Head::read(&path).unwrap_err(), Unread::Gone);
        let whole = copy_at(&path, None);
        fs::write(&path, &whole).unwrap();
        assert!(Head::read(&path).unwrap().label_at(&path).is_some());
        fs::write(&path, []).unwrap();
        assert_eq!(Head::read(&path).unwrap_err(), Unread::Blank);
        for cut in [1, 40] {
            fs::write(&path, &whole[..cut]).unwrap();
            assert_eq!(Head::read(&path).unwrap_err(), Unread::Damaged, "{cut}");
        }
        fs::write(&path, "someone's letter").unwrap();
        assert_eq!(Head::read(&path).unwrap_err(), Unread::Damaged);
        let ordinary = encode(&Project::new(ProjectSettings::default())).unwrap();
        fs::write(&path, ordinary).unwrap();
        assert!(Head::read(&path).unwrap().label_at(&path).is_none());
    }

    /// Копия не подтверждает сама себя: файл проекта — это не она, где бы она ни лежала. Переложили её руками — спросят лишний раз, но не промолчат.
    #[test]
    fn a_copy_is_not_a_file_that_covers_it() {
        let folder = TempDir::new("copy-covers");
        let [path, by_hand] = ["one.fcreator", "two.fcreator"].map(|name| folder.file(name));
        fs::write(&path, copy_at(&path, None)).unwrap();
        fs::copy(&path, &by_hand).unwrap();
        let mark = marks().own().unwrap();
        assert!(!file_covers(&path, &mark) && !file_covers(&by_hand, &mark));
        // Открыли её и сохранили — это уже проект, и работа в нём есть.
        let loaded = load_document(&by_hand).unwrap();
        let record = ProjectRecord::of_project(&loaded.document, None).marked(&loaded.marks);
        save_document(record, &by_hand, &AtomicProjectWriter::new()).unwrap();
        assert!(file_covers(&by_hand, &mark));
    }

    /// Путь, которого не записать текстом: узнают копию и там.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_place_with_any_name_is_recognized() {
        use std::os::unix::ffi::OsStrExt as _;
        let folder = TempDir::new("copy-odd-name");
        let odd = std::ffi::OsStr::from_bytes(b"fil\xffm.fcreator");
        let path = folder.path().join(odd);
        fs::write(&path, copy_at(&path, Some(&path))).unwrap();
        let head = Head::of(&path);
        assert_eq!(head.label_at(&path).unwrap().clone().into_former(), None);
    }

    /// Копия отличается от самого проекта одной пометкой, и лежит та раньше него.
    #[test]
    fn a_copy_differs_from_its_project_by_the_label_alone() {
        let film = Project::new(ProjectSettings::default());
        let marks = marks();
        let record = ProjectRecord::of_project(&film, None).marked(&marks);
        let mut copy: serde_json::Value =
            serde_json::from_slice(&copy_at(Path::new("/x/one.fcreator"), None)).unwrap();
        let label = copy.as_object_mut().unwrap().remove(COPY).unwrap();
        assert_ne!(label["at"], NOWHERE);
        let project: serde_json::Value = serde_json::from_slice(&encode(record).unwrap()).unwrap();
        assert_eq!(copy, project);
    }
}
