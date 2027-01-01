//! Отметки работы: до какого места дошла работа, которая в этом файле лежит.
//!
//! По содержимому двух записей одного проекта не сказать, вошла ли прежняя в новую: прежнего человек мог с тех пор и сам убрать. Поэтому каждое
//! открытие проекта получает своё число, а файл помнит, до какого места дошла работа каждого открытия, которое в нём побывало. По этому и узнают,
//! нужна ли ещё копия, которую не успели убрать.
//!
//! Отметки — не часть документа: отмена их не возвращает, а редактор, который о них не знает, потеряет их без вреда. Тогда о копии просто спросят.
use super::read::read_record;
use crate::model::identity::ProjectId;
use serde::{
    Deserialize, Deserializer as _, Serialize,
    de::{Error as _, IgnoredAny, MapAccess, Visitor},
};
use std::{fmt, fs::File, io::BufReader, path::Path};

/// Сколько открытий помнит файл. Не настройка: нужны они, только пока где-то лежит неубранная копия, а случается это после сбоя. О копии старше
/// этого спросят лишний раз, и только.
const REMEMBERED: usize = 32;

/// Имя поля в файле проекта.
const FIELD: &str = "marks";
/// Поле, с которого начинается сам проект: отметки лежат раньше него.
const PROJECT: &str = "project";

/// Одно открытие проекта. Второго такого не бывает: ни в другом запуске, ни на другом компьютере.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Opening(ProjectId);

impl Opening {
    /// `id` — число, которого ещё никому не давали.
    pub const fn new(id: ProjectId) -> Self {
        Self(id)
    }
}

/// Место, до которого дошла работа одного открытия.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkMark {
    pub opening: Opening,
    /// Версия работы: назад она не идёт и после отмены.
    pub work: u64,
    /// Сколько раз меняли показанную ветку.
    pub choices: u64,
}

impl WorkMark {
    fn covers(&self, other: &Self) -> bool {
        self.opening == other.opening && self.work >= other.work && self.choices >= other.choices
    }
}

/// Всё, что вошло в одну запись: первой её собственная отметка, дальше те, от кого эта работа пошла.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Vec<MarkFile>", into = "Vec<MarkFile>")]
pub struct WorkMarks(Vec<WorkMark>);

/// Отметка в файле.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct MarkFile {
    opening: String,
    work: u64,
    #[serde(default, skip_serializing_if = "is_zero")]
    choices: u64,
}

#[expect(clippy::trivially_copy_pass_by_ref, reason = "так просит serde")]
const fn is_zero(number: &u64) -> bool {
    *number == 0
}

impl From<Vec<MarkFile>> for WorkMarks {
    /// Непонятную отметку пропускают: открыть проект она не мешает.
    fn from(file: Vec<MarkFile>) -> Self {
        let marks = file.into_iter().filter_map(|mark| {
            Some(WorkMark {
                opening: Opening(ProjectId::parse(&mark.opening)?),
                work: mark.work,
                choices: mark.choices,
            })
        });
        Self(marks.take(REMEMBERED).collect())
    }
}

impl From<WorkMarks> for Vec<MarkFile> {
    fn from(marks: WorkMarks) -> Self {
        let marks = marks.0.into_iter();
        marks
            .map(|mark| MarkFile {
                opening: mark.opening.0.to_string(),
                work: mark.work,
                choices: mark.choices,
            })
            .collect()
    }
}

impl WorkMarks {
    pub const fn none() -> Self {
        Self(Vec::new())
    }

    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Собственная отметка этой записи. `None` — записали её раньше, чем отметки появились.
    pub fn own(&self) -> Option<WorkMark> {
        self.0.first().copied()
    }

    /// Вошла ли сюда вся работа до `mark`.
    pub fn cover(&self, mark: &WorkMark) -> bool {
        self.0.iter().any(|own| own.covers(mark))
    }

    /// То, что здесь уже было, и поверх него работа до `mark`.
    #[must_use]
    pub fn continued(&self, mark: WorkMark) -> Self {
        let former = self.0.iter().filter(|own| own.opening != mark.opening);
        let marks = std::iter::once(mark).chain(former.copied());
        Self(marks.take(REMEMBERED).collect())
    }

    /// Отметки файла, не читая самого проекта: лежат они в первых строках. Не прочлись — их и нет.
    fn at_the_top_of(path: &Path) -> Self {
        let mut found = Self::default();
        if let Ok(file) = File::open(path) {
            let mut reader = serde_json::Deserializer::from_reader(BufReader::new(file));
            // До конца не дочитывают нарочно, и разбор на этом обрывается: ответ уже в руках.
            let _ = reader.deserialize_map(Top(&mut found));
        }
        found
    }
}

/// Читает файл до самого проекта.
struct Top<'a>(&'a mut WorkMarks);

impl<'de> Visitor<'de> for Top<'_> {
    type Value = ();

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a project file")
    }

    fn visit_map<Map: MapAccess<'de>>(self, mut map: Map) -> Result<(), Map::Error> {
        while let Some(name) = map.next_key::<String>()? {
            match name.as_str() {
                FIELD => *self.0 = map.next_value()?,
                PROJECT => return Err(Map::Error::custom("the rest is not needed")),
                _ => _ = map.next_value::<IgnoredAny>()?,
            }
        }
        Ok(())
    }
}

/// Лежит ли в этом файле вся работа до `mark`. Отметке верят, только когда и сам проект за ней читается: копию ради испорченного файла прятать
/// нельзя.
pub fn file_covers(path: &Path, mark: &WorkMark) -> bool {
    WorkMarks::at_the_top_of(path).cover(mark)
        && read_record(path).is_ok_and(|(decoded, _)| decoded.marks.cover(mark))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{project::Project, settings::ProjectSettings},
        project_file::{
            AtomicProjectWriter, InFile, ProjectRecord, load_document, raise_counter, save_document,
        },
        test_support::TempDir,
    };

    fn mark(opening: u128, work: u64) -> WorkMark {
        WorkMark {
            opening: Opening::new(ProjectId::from_random(opening)),
            work,
            choices: 0,
        }
    }

    /// Покрывает только своё открытие и только до своего места, а выбор ветки — тоже место.
    #[test]
    fn work_is_covered_up_to_its_mark() {
        let marks = WorkMarks::default()
            .continued(mark(1, 5))
            .continued(mark(2, 3));
        assert_eq!(marks.own(), Some(mark(2, 3)));
        assert!(marks.cover(&mark(1, 5)) && marks.cover(&mark(2, 1)));
        assert!(!marks.cover(&mark(1, 6)) && !marks.cover(&mark(3, 0)));
        let chosen = WorkMark {
            choices: 1,
            ..mark(1, 2)
        };
        assert!(!marks.cover(&chosen));
        let again = marks.continued(mark(1, 9));
        assert_eq!(again, WorkMarks(vec![mark(1, 9), mark(2, 3)]));
    }

    #[test]
    fn only_the_last_openings_are_remembered() {
        let openings = 0..REMEMBERED as u128 + 5;
        let marks = openings.fold(WorkMarks::default(), |marks, opening| {
            marks.continued(mark(opening, 1))
        });
        assert_eq!(marks.0.len(), REMEMBERED);
        assert!(!marks.cover(&mark(4, 1)) && marks.cover(&mark(5, 1)));
    }

    /// Отметки доходят до файла и обратно, счёт номеров их не теряет, а испорченному файлу и непонятной отметке не верят.
    #[test]
    fn a_file_remembers_its_marks() {
        let folder = TempDir::new("work-marks");
        let path = folder.file("film.fcreator");
        let writer = AtomicProjectWriter::new();
        let film = Project::new(ProjectSettings::default());
        let marks = WorkMarks::default().continued(mark(7, 4));
        let record = ProjectRecord::of_project(&film, None).marked(&marks);
        let print = save_document(record, &path, &writer).unwrap().print;
        assert_eq!(load_document(&path).unwrap().marks, marks);
        assert!(file_covers(&path, &mark(7, 4)) && !file_covers(&path, &mark(7, 5)));

        let known = InFile {
            document: &film,
            print,
        };
        raise_counter(&path, (known, 900), &writer).unwrap();
        assert!(file_covers(&path, &mark(7, 4)), "счёт стёр отметки");

        let text = std::fs::read_to_string(&path).unwrap();
        let cut = &text[..text.len() / 2];
        assert!(cut.contains(FIELD));
        std::fs::write(&path, cut).unwrap();
        assert!(!file_covers(&path, &mark(7, 4)), "проект не читается");
        let odd = text.replace(&mark(7, 4).opening.0.to_string(), "not a number");
        std::fs::write(&path, odd).unwrap();
        assert!(load_document(&path).unwrap().marks.is_empty());
        save_document(&film, &path, &writer).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(FIELD), "без работы нет и отметок");
    }
}
