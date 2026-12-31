//! О каком времени файл журнала рассказывает. Одного «от первой главы до последней» мало: глава посреди файла могла пропасть, а запись о
//! потере говорит о миге лишь то, что его здесь нет.
use crate::{
    chapter::{Gist, gist_of},
    entry::Period,
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Telling {
    /// Время, о котором есть сами записи или известно, что ничего не случилось. Главы подряд слиты в один кусок.
    recalled: Vec<Period>,
    /// Время, о котором сказано только, что оно потеряно.
    lost: Vec<Period>,
}

impl Telling {
    /// Прибавляет главу файла. Неразборчивая ни о чём не рассказывает.
    pub fn add(&mut self, chapter: &[u8]) {
        let Ok(Gist {
            period,
            is_only_loss,
        }) = gist_of(chapter)
        else {
            return;
        };
        let periods = if is_only_loss {
            &mut self.lost
        } else {
            &mut self.recalled
        };
        match periods.last_mut() {
            Some(last) if last.overlaps(period) => *last = last.joined(period),
            _ => periods.push(period),
        }
    }

    /// Есть ли в файле хоть что-то об этом времени, кроме того, что оно потеряно.
    pub fn recalls(&self, period: Period) -> bool {
        self.recalled.iter().any(|own| own.overlaps(period))
    }

    /// Всё время, которого файл касается: и рассказанное, и названное потерянным.
    pub fn periods(&self) -> impl Iterator<Item = Period> {
        self.recalled.iter().chain(&self.lost).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        chapter::ChapterWriter,
        entry::{Loss, LossReason, LostRecords},
        settings::Levels,
    };
    use trace::{Level, Moment};

    fn between(from: i64, to: i64) -> Period {
        let [from, to] = [from, to].map(Moment::from_nanoseconds);
        Period { from, to }
    }

    /// Глава без единой записи: с потерей по этой причине или просто о тишине.
    fn chapter(period: Period, reason: Option<LossReason>) -> Vec<u8> {
        let mut chapter = ChapterWriter::default();
        if let Some(reason) = reason {
            chapter.lose(Loss::of_many(reason, LostRecords::Unknown, period));
        }
        chapter.finish(period, &Levels::everywhere(Level::Trace), &[])
    }

    fn told_by(chapters: &[Vec<u8>]) -> Telling {
        let mut telling = Telling::default();
        chapters.iter().for_each(|chapter| telling.add(chapter));
        telling
    }

    /// Между главами дыра: файл о ней молчит, хотя рассказывает и о том, что было раньше, и о том, что позже.
    #[test]
    fn a_hole_between_chapters_is_not_told() {
        let periods = [between(0, 10), between(10, 20), between(50, 60)];
        let telling = told_by(&periods.map(|period| chapter(period, None)));
        assert!(telling.recalls(between(5, 15)) && telling.recalls(between(55, 70)));
        assert!(!telling.recalls(between(30, 40)));
        let pieces: Vec<Period> = telling.periods().collect();
        assert_eq!(pieces, [between(0, 20), between(50, 60)]);
    }

    /// Пропавшая глава не рассказана, но времени её файл касается. А вытесненное из памяти до диска и не дошло бы: глава о нём дошла целиком.
    #[test]
    fn only_a_chapter_that_missed_the_disk_is_lost() {
        let period = between(0, 10);
        for (reason, is_told) in [
            (LossReason::QueueFull, false),
            (LossReason::StorageFailed, false),
            (LossReason::QuotaReached, false),
            (LossReason::FolderBusy, false),
            (LossReason::Displaced, true),
            (LossReason::BeingWritten, true),
            (LossReason::NoRing, true),
        ] {
            let telling = told_by(&[chapter(period, Some(reason))]);
            assert_eq!(telling.recalls(period), is_told, "{reason:?}");
            assert_eq!(telling.periods().count(), 1, "{reason:?}");
        }
    }

    #[test]
    fn a_damaged_chapter_and_an_empty_file_tell_nothing() {
        let telling = told_by(&[vec![0xFF; 3]]);
        assert_eq!(telling, Telling::default());
        assert!(!telling.recalls(Period::ALWAYS));
        assert_eq!(telling.periods().count(), 0);
    }
}
