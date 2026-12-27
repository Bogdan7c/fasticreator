//! О каком времени журнал на диске на самом деле рассказывает. Главы одного включения стыкуются без щелей,
//! поэтому дыра между соседними значит одно из двух: файл удалили или приёмник тогда не писал. Молчание в
//! дыре не должно сойти за тишину в программе.
use crate::{
    entry::{Loss, LossReason, LostRecords, Period},
    history::{just_after, just_before},
};
use std::collections::BTreeSet;
use trace::Moment;

/// Номер файла в запуске. Номера идут подряд, и пропуск значит, что файла здесь нет.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct FileNumber(pub u64);

impl FileNumber {
    pub const FIRST: Self = Self(1);
}

/// Дошёл ли читающий до начала запуска.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Beginning {
    Reached,
    /// Старые файлы он оставил и сказал об этом сам.
    LeftUnread,
}

/// Глава и файл, в котором она лежит.
#[derive(Clone, Copy)]
struct Covered {
    period: Period,
    file: FileNumber,
}

/// Собирает прочитанное и называет дыры.
#[derive(Default)]
pub(crate) struct Coverage {
    /// Файлы, которые открылись. Испорченный тоже здесь: о порче он говорит сам.
    present: BTreeSet<FileNumber>,
    chapters: Vec<Covered>,
    /// Файл был в перечне и пропал, пока журнал читали.
    vanished: Option<FileNumber>,
}

impl Coverage {
    pub fn add(&mut self, file: FileNumber, chapters: impl IntoIterator<Item = Period>) {
        self.present.insert(file);
        let covered = chapters.into_iter().map(|period| Covered { period, file });
        self.chapters.extend(covered);
    }

    pub fn vanish(&mut self, file: FileNumber) {
        self.vanished = self.vanished.max(Some(file));
    }

    /// Дыры, о которых ещё не сказано в `told`.
    pub fn holes(mut self, told: &[Loss], beginning: Beginning) -> Vec<Loss> {
        // Рассказ о пропусках ложится в файл раньше главы, которая ждала в очереди перед ними.
        self.chapters.sort_by_key(|chapter| chapter.period.from);
        let mut holes = Vec::new();
        let mut reached: Option<(Moment, FileNumber)> = None;
        for chapter in &self.chapters {
            let Covered { period, file } = *chapter;
            match reached {
                None if beginning == Beginning::Reached
                    && self.is_file_absent(FileNumber::FIRST, file) =>
                {
                    holes.push(hole(LossReason::Removed, None, Some(period.from)));
                }
                None => {}
                Some((end, last)) if period.from > just_after(end) => {
                    let is_removed = self.is_file_absent(last.min(file), last.max(file));
                    let reason = if is_removed {
                        LossReason::Removed
                    } else {
                        LossReason::NotRecorded
                    };
                    let gap = hole(reason, Some(end), Some(period.from));
                    if is_removed || !is_damage_told(told, gap.during) {
                        holes.push(gap);
                    }
                }
                Some(_) => {}
            }
            if reached.is_none_or(|(end, _)| period.to > end) {
                reached = Some((period.to, file));
            }
        }
        // Пропал самый свежий: докуда он дошёл, неизвестно.
        let last_present = self.present.last();
        if let Some(vanished) = self.vanished
            && last_present.is_none_or(|present| vanished > *present)
        {
            let end = reached.map(|(end, _)| end);
            holes.push(hole(LossReason::Removed, end, None));
        }
        holes
    }

    /// Есть ли пропуск в нумерации от одного файла до другого.
    fn is_file_absent(&self, from: FileNumber, to: FileNumber) -> bool {
        let present = self.present.range(from..=to).count() as u64;
        present < to.0.saturating_sub(from.0) + 1
    }
}

/// Время строго между прочитанным. `None` — с этой стороны не прочитано ничего.
fn hole(reason: LossReason, after: Option<Moment>, before: Option<Moment>) -> Loss {
    let during = Period {
        from: after.map_or(Period::ALWAYS.from, just_after),
        to: before.map_or(Period::ALWAYS.to, just_before),
    };
    Loss::of_many(reason, LostRecords::Unknown, during)
}

fn is_damage_told(told: &[Loss], during: Period) -> bool {
    told.iter().any(|loss| {
        let is_damage = matches!(loss.reason, LossReason::Damaged | LossReason::CutOff);
        is_damage && loss.during.overlaps(during)
    })
}
