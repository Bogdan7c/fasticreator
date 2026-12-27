//! Чтение журнала с диска: своего, прошлых запусков и того, что остался после гибели программы.
use crate::{
    block::{BlockKind, Fault, Part, parts},
    chapter::{Chapter, Opening},
    disk::is_journal_file,
    entry::{Loss, LossReason, LostRecords, Period},
    storage::{Storage, Storages, StoredFile},
    story::Story,
};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    io::{self, Read},
    num::NonZeroUsize,
    path::Path,
    time::SystemTime,
};
use trace::Moment;

/// Один запуск программы: его файлы читаются вместе, а время у них общее.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    /// Начало имени его файлов. Поздние запуски идут позже по алфавиту.
    pub name: String,
    pub files: Vec<StoredFile>,
}

impl Session {
    pub fn bytes(&self) -> u64 {
        self.files.iter().map(|file| file.bytes).sum()
    }

    /// Когда писали в последний раз.
    pub fn modified(&self) -> Option<SystemTime> {
        self.files.iter().filter_map(|file| file.modified).max()
    }
}

/// Чем закончился файл и что в нём не прочиталось.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FileCheck {
    pub name: String,
    pub chapters: usize,
    pub ending: Ending,
    pub faults: Vec<FaultPlace>,
}

impl FileCheck {
    pub fn is_whole(&self) -> bool {
        self.faults.is_empty() && self.ending == Ending::Closed
    }
}

crate::forms::named_kinds! {
    pub enum Ending {
        /// Последний блок на месте: всё, что писали, дошло.
        Closed = "closed",
        /// Последнего блока нет: файл ещё пишут или запись оборвалась. Все целые блоки прочитаны.
        Open = "open",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct FaultPlace {
    pub fault: Fault,
    pub at: usize,
    pub bytes: usize,
}

/// Папка журнала.
pub struct Journal {
    storage: Box<dyn Storage>,
}

impl Journal {
    pub fn open(storages: &dyn Storages, folder: &Path) -> io::Result<Self> {
        let storage = storages.folder(folder)?;
        Ok(Self { storage })
    }

    /// Запуски, старые раньше новых.
    pub fn sessions(&mut self) -> io::Result<Vec<Session>> {
        let mut sessions = BTreeMap::<String, Vec<StoredFile>>::new();
        for file in self.storage.files()? {
            if !is_journal_file(&file.name) {
                continue;
            }
            let run = file.name.rsplit_once('-').map_or("", |(run, _)| run);
            sessions.entry(run.to_owned()).or_default().push(file);
        }
        let ordered = sessions.into_iter().map(|(name, mut files)| {
            files.sort_by(|one, other| one.name.cmp(&other.name));
            Session { name, files }
        });
        Ok(ordered.collect())
    }

    /// Записи одного запуска за время `during`, не больше `most` последних. Файлы читаются с конца, пока
    /// записей не хватит: весь журнал в память не поднимается.
    pub fn read(
        &mut self,
        session: &Session,
        during: Period,
        most: NonZeroUsize,
    ) -> io::Result<(Story, Vec<FileCheck>)> {
        let mut story = Story::default();
        let mut checks = Vec::new();
        for file in session.files.iter().rev() {
            if story.entries().len() >= most.get() {
                lose_older(&mut story, LossReason::ReadLimit);
                break;
            }
            let mut bytes = Vec::new();
            match self.storage.open(&file.name) {
                Ok(mut content) => content.read_to_end(&mut bytes)?,
                // Журнал читают, не останавливая записи: старый файл мог уйти по квоте после перечисления.
                // Удаляют с самых старых, поэтому дальше искать нечего.
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    lose_older(&mut story, LossReason::Removed);
                    break;
                }
                Err(error) => return Err(error),
            };
            checks.push(read_file(&bytes, &file.name, during, &mut story));
        }
        checks.reverse();
        Ok((story.finish(during, most.get()), checks))
    }
}

/// Всё старше уже прочитанного в рассказ не вошло.
fn lose_older(story: &mut Story, reason: LossReason) {
    let read = story.period();
    let during = Period {
        from: Period::ALWAYS.from,
        to: read.map_or(Period::ALWAYS.to, |read| read.from),
    };
    let loss = Loss::of_many(reason, LostRecords::Unknown, during);
    story.losses.push(loss);
}

/// Складывает целые главы файла в рассказ, а испорченные и оборванные места — в его потери.
pub(crate) fn read_file(file: &[u8], name: &str, during: Period, story: &mut Story) -> FileCheck {
    let mut check = FileCheck {
        name: name.to_owned(),
        chapters: 0,
        ending: Ending::Open,
        faults: Vec::new(),
    };
    let mut gaps = Gaps::default();
    for part in parts(file) {
        let fault = match part {
            Part::Fault { fault, bytes } => Some((fault, bytes)),
            Part::Block {
                kind,
                content,
                bytes,
            } => {
                let understood = match kind {
                    BlockKind::Opening => {
                        Opening::decoded(&content).map(|opening| story.set_opening(opening))
                    }
                    BlockKind::Closing => {
                        check.ending = Ending::Closed;
                        Ok(())
                    }
                    BlockKind::Chapter => Chapter::decoded(&content).map(|chapter| {
                        check.chapters += 1;
                        gaps.pass(chapter.period);
                        if chapter.period.overlaps(during) {
                            story.add(chapter);
                        }
                    }),
                };
                let is_understood = understood.is_ok();
                (!is_understood).then_some((Fault::NotUnderstood, bytes))
            }
        };
        if let Some((fault, bytes)) = fault {
            gaps.open(fault);
            check.faults.push(FaultPlace {
                fault,
                at: bytes.start,
                bytes: bytes.len(),
            });
        }
    }
    story.losses.extend(gaps.found);
    check
}

/// Когда случилось пропавшее: между соседними целыми главами.
#[derive(Default)]
struct Gaps {
    found: Vec<Loss>,
    /// Столько последних пропаж ещё ждут главы, которая ограничит их сверху.
    unbounded: usize,
    last: Option<Moment>,
}

impl Gaps {
    fn open(&mut self, fault: Fault) {
        let reason = match fault {
            Fault::CutOff => LossReason::CutOff,
            Fault::Damaged | Fault::TooNew | Fault::NotUnderstood => LossReason::Damaged,
        };
        let during = Period {
            from: self.last.unwrap_or(Period::ALWAYS.from),
            to: Period::ALWAYS.to,
        };
        self.found
            .push(Loss::of_many(reason, LostRecords::Unknown, during));
        self.unbounded += 1;
    }

    fn pass(&mut self, chapter: Period) {
        let bounded = self.found.len() - self.unbounded;
        for gap in &mut self.found[bounded..] {
            gap.during.to = chapter.from.max(gap.during.from);
        }
        self.unbounded = 0;
        self.last = Some(chapter.to);
    }
}
