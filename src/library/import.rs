//! Карточки файлов, которые человек ввозит из этого окна, пока они не стали материалом проекта.
//!
//! Читает файлы служба `media.import`, а здесь только то, что видно в библиотеке: файл выбран, его читают или он не прочитался. Готовый файл становится источником
//! документа, и карточки у него больше нет. Несостоявшийся ввоз — не содержимое проекта: в файл проекта он не попадает.
use crate::{
    media::{MediaFailure, MediaPath},
    model::ids::ClipId,
};
use protocol::VariantId;

/// Номер карточки. Живёт, пока открыт проект.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImportId(u64);

impl ImportId {
    #[cfg(test)]
    pub(crate) const fn from_value(value: u64) -> Self {
        Self(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportStatus {
    /// Файл выбран, но до него ещё не дошли.
    Queued,
    Probing,
    /// Не прочитался: карточка объясняет почему и предлагает повторить.
    Failed {
        reason: MediaFailure,
    },
}

/// Кому и где нужен файл. Повторить просьбу значит попросить о том же, даже если открыта уже другая ветка.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportPurpose {
    pub variant: VariantId,
    /// Частицы, которым он станет картинкой. `None` — он нужен библиотеке.
    pub particles: Option<ClipId>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImportJob {
    id: ImportId,
    path: MediaPath,
    purpose: ImportPurpose,
    status: ImportStatus,
}

impl ImportJob {
    pub const fn id(&self) -> ImportId {
        self.id
    }

    pub fn name(&self) -> &str {
        self.path.file_name()
    }

    pub const fn path(&self) -> &MediaPath {
        &self.path
    }

    #[cfg(test)]
    pub const fn purpose(&self) -> ImportPurpose {
        self.purpose
    }

    pub const fn status(&self) -> ImportStatus {
        self.status
    }

    pub const fn is_queued(&self) -> bool {
        matches!(self.status, ImportStatus::Queued)
    }

    pub const fn is_probing(&self) -> bool {
        matches!(self.status, ImportStatus::Probing)
    }

    pub const fn failure(&self) -> Option<MediaFailure> {
        match self.status {
            ImportStatus::Failed { reason } => Some(reason),
            _ => None,
        }
    }
}

/// Карточки в том порядке, в каком файлы выбрали.
#[derive(Debug, Clone, Default)]
pub struct ImportQueue {
    jobs: Vec<ImportJob>,
    next_number: u64,
}

impl ImportQueue {
    /// Заводит карточки. Файл, который уже в проекте или уже ждёт здесь для библиотеки той же ветки, второй не получает. А картинка частиц нужна именно им: у каждой просьбы
    /// своя карточка, и прежняя неудача с тем же файлом уступает место новой.
    pub fn enqueue<'a>(
        &mut self,
        paths: impl IntoIterator<Item = &'a MediaPath>,
        purpose: ImportPurpose,
        already_present: impl Fn(&MediaPath) -> bool,
        out: &mut Vec<ImportId>,
    ) {
        for path in paths {
            let is_same = |job: &ImportJob| job.path == *path && job.purpose == purpose;
            if purpose.particles.is_some() {
                self.jobs
                    .retain(|job| !(is_same(job) && job.failure().is_some()));
            } else if self.jobs.iter().any(is_same) {
                continue;
            }
            if already_present(path) {
                continue;
            }
            let id = ImportId(self.next_number);
            self.next_number += 1;
            self.jobs.push(ImportJob {
                id,
                path: path.clone(),
                purpose,
                status: ImportStatus::Queued,
            });
            out.push(id);
        }
    }

    pub fn jobs(&self) -> &[ImportJob] {
        &self.jobs
    }

    pub fn get(&self, id: ImportId) -> Option<&ImportJob> {
        self.jobs.iter().find(|job| job.id == id)
    }

    /// Ждут ли ещё чего-нибудь. Отказавшая карточка ждёт человека, а не службу.
    #[cfg(test)]
    pub fn has_work(&self) -> bool {
        let mut jobs = self.jobs.iter();
        jobs.any(|job| job.is_queued() || job.is_probing())
    }

    /// Файл начали читать. О том, что уже кончилось, это не говорит.
    pub fn mark_probing(&mut self, id: ImportId) {
        self.set(id, ImportStatus::Probing);
    }

    pub fn mark_failed(&mut self, id: ImportId, reason: MediaFailure) {
        self.set(id, ImportStatus::Failed { reason });
    }

    fn set(&mut self, id: ImportId, status: ImportStatus) {
        if let Some(job) = self.jobs.iter_mut().find(|job| job.id == id) {
            job.status = status;
        }
    }

    /// Карточка снова ждёт. Отдаёт файл, о котором просят ещё раз, и для кого. `None` — повторять нечего.
    pub fn retry(&mut self, id: ImportId) -> Option<(MediaPath, ImportPurpose)> {
        let mut jobs = self.jobs.iter_mut();
        let job = jobs.find(|job| job.id == id && job.failure().is_some())?;
        job.status = ImportStatus::Queued;
        Some((job.path.clone(), job.purpose))
    }

    pub fn remove(&mut self, id: ImportId) -> Option<ImportJob> {
        let position = self.jobs.iter().position(|job| job.id == id)?;
        Some(self.jobs.remove(position))
    }

    /// Открыли другой проект.
    pub fn clear(&mut self) {
        self.jobs.clear();
    }
}
