//! Отметки работы: до какого места дошла работа, которая в этом файле лежит.
//!
//! По содержимому двух записей одного проекта не сказать, вошла ли прежняя в новую: прежнего человек мог с тех пор и сам убрать. Поэтому каждое
//! открытие проекта получает своё число, а файл помнит, до какого места дошла работа каждого открытия, которое в нём побывало. По этому и узнают,
//! нужна ли ещё копия, которую не успели убрать.
//!
//! Отметки — не часть документа: отмена их не возвращает, а редактор, который о них не знает, потеряет их без вреда. Тогда о копии просто спросят.
use super::print::FilePrint;
use crate::model::identity::ProjectId;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use std::fmt;

/// Сколько открытий помнит файл. Не настройка: нужны они, только пока где-то лежит неубранная копия, а случается это после сбоя. О копии старше
/// этого спросят лишний раз, и только.
const REMEMBERED: usize = 32;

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
    /// Место работы из файла, который записали раньше, чем отметки появились: само её содержимое. У одного файла оно одно, сколько бы раз его ни прочли.
    pub fn of_unmarked(print: FilePrint) -> Self {
        Self {
            opening: Opening(ProjectId::from_random(print.number())),
            work: 0,
            choices: 0,
        }
    }

    /// Вся работа этого открытия, сколько бы её ни вышло. Так от неё отказываются: что бы ни дописали потом, решение уже есть.
    pub const fn whole(opening: Opening) -> Self {
        Self {
            opening,
            work: u64::MAX,
            choices: u64::MAX,
        }
    }

    fn covers(&self, other: &Self) -> bool {
        self.opening == other.opening && self.work >= other.work && self.choices >= other.choices
    }
}

impl fmt::Display for WorkMark {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}-{}-{}", self.opening.0, self.work, self.choices)
    }
}

/// Всё, что вошло в одну запись: первой её собственная отметка, дальше те, от кого эта работа пошла.
///
/// Прочитанным отметкам верят или всем, или ни одной. Выпади из них первая — её место заняла бы отметка прошлого открытия, а та есть и в файле проекта: копию с новой работой приняли бы за
/// лишнюю и убрали.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "MarksFile", into = "Vec<MarkFile>")]
pub struct WorkMarks(Vec<WorkMark>);

/// Отметки в файле. Испорченными они бывают как угодно, и открыть проект это не мешает.
#[derive(Deserialize)]
#[serde(untagged)]
enum MarksFile {
    Whole(Vec<MarkFile>),
    /// Что там вместо отметок, неважно.
    Damaged(IgnoredAny),
}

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

impl From<MarksFile> for WorkMarks {
    /// Не разобралась хоть одна — неизвестны все: о такой работе не сказано ничего.
    fn from(file: MarksFile) -> Self {
        let MarksFile::Whole(file) = file else {
            return Self::none();
        };
        let marks = file.into_iter().map(|mark| {
            Some(WorkMark {
                opening: Opening(ProjectId::parse(&mark.opening)?),
                work: mark.work,
                choices: mark.choices,
            })
        });
        let marks: Option<Vec<_>> = marks.take(REMEMBERED).collect();
        marks.map_or_else(Self::none, Self)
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

    /// Вошла ли сюда вся работа, которая есть в `other`. Об отметках там не сказано — не узнать.
    pub fn cover_all(&self, other: &Self) -> bool {
        other.own().is_some_and(|mark| self.cover(&mark))
    }

    /// То, что здесь уже было, и поверх него работа до `mark`.
    #[must_use]
    pub fn continued(&self, mark: WorkMark) -> Self {
        let former = self.0.iter().filter(|own| own.opening != mark.opening);
        let marks = std::iter::once(mark).chain(former.copied());
        Self(marks.take(REMEMBERED).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{project::Project, settings::ProjectSettings},
        project_file::{
            AtomicProjectWriter, InFile, ProjectRecord, file_covers, load_document, raise_counter,
            save_document,
        },
        test_support::TempDir,
    };

    /// Имя поля в файле проекта.
    const FIELD: &str = "marks";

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

    /// Испортилась одна отметка — неизвестны все, как бы она ни испортилась: оставшиеся сказали бы о работе неправду. Сам проект при этом открывается.
    #[test]
    fn one_damaged_mark_makes_all_of_them_unknown() {
        let folder = TempDir::new("work-marks-damaged");
        let path = folder.file("film.fcreator");
        let film = Project::new(ProjectSettings::default());
        let marks = WorkMarks::none()
            .continued(mark(1, 5))
            .continued(mark(2, 6));
        let record = ProjectRecord::of_project(&film, None).marked(&marks);
        save_document(record, &path, &AtomicProjectWriter::new()).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        for of in [mark(1, 5), mark(2, 6)] {
            let name = of.opening.0.to_string();
            let spoilt = [
                text.replace(&name, "not a number"),
                text.replace(&format!("\"{name}\""), "17"),
                text.replace(&name, &format!("{name}{name}")),
            ];
            for odd in spoilt {
                assert_ne!(odd, text);
                std::fs::write(&path, odd).unwrap();
                let loaded = load_document(&path).unwrap();
                assert_eq!(loaded.document, film);
                assert!(loaded.marks.is_empty(), "{:?}", loaded.marks);
                assert!(!file_covers(&path, &mark(1, 5)) && !file_covers(&path, &mark(2, 6)));
            }
        }
    }

    /// Отметки доходят до файла и обратно, счёт номеров их не теряет, а испорченному файлу не верят.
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
        save_document(&film, &path, &writer).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains(FIELD), "без работы нет и отметок");
    }
}
