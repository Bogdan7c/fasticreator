//! Файл, в котором ищут предмет: где он лежит, каким цветом снят и какую его часть смотреть.
use crate::{
    engine::ports::input,
    model::{
        ids::MediaId,
        project::Project,
        time::{Time, TimeSpan},
        tracking::TrackedObject,
    },
};
use document::file_stamp::{ContentMark, FileStamp};
use kernel::reasons;
use operations::{
    Fault,
    reasons::{MEDIA_HAS_NO_PICTURE, VALUE_OUT_OF_RANGE},
    wire::{Around, Wire as _, ids::Numbered as _, time::SourceMoment},
};
use protocol::{JobId, Refusal, RefusalCode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Часть файла: начало входит, конец — нет.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Part {
    start: SourceMoment,
    end: SourceMoment,
}

impl Part {
    pub(super) fn write(span: TimeSpan) -> Self {
        Self {
            start: SourceMoment::write(&span.start()),
            end: SourceMoment::write(&span.end()),
        }
    }

    pub(super) fn read(self, around: &Around<'_>) -> Result<TimeSpan, Fault> {
        let (start, end) = (self.start.read(around)?, self.end.read(around)?);
        Ok(TimeSpan::new(start, end))
    }
}

/// Видео библиотеки, каким его откроют.
pub(super) struct Footage {
    pub file: PathBuf,
    pub profile: Option<color::Profile>,
    length: Time,
}

impl Footage {
    /// `field` — где в просьбе это видео назвали.
    pub fn of(document: &Project, source: MediaId, field: &str) -> Result<Self, Refusal> {
        let known = document.media_source(source);
        let known = known.filter(|own| !own.is_still() && own.frame_size().is_some());
        let known = known.ok_or_else(|| {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            refusal.because(MEDIA_HAS_NO_PICTURE).in_field(field)
        })?;
        let file = known.asset_path().ok_or_else(|| {
            let refusal = Refusal::new(RefusalCode::NotAllowedHere);
            let refusal = refusal.because(reasons::MEDIA_FILE_MISSING);
            refusal.with("media", source.name())
        })?;
        Ok(Self {
            file: PathBuf::from(file),
            profile: known.color().profile(),
            length: known.duration(),
        })
    }

    /// Какую часть смотреть; не названа — весь файл. Кадр `at` из поля `at_field` лежит внутри.
    pub fn part(
        &self,
        (part, part_field): (Option<Part>, &str),
        (at, at_field): (Time, &str),
        around: &Around<'_>,
    ) -> Result<TimeSpan, Refusal> {
        let span = match part {
            None => TimeSpan::new(Time::ZERO, self.length),
            Some(part) => TimeSpan::new(
                input::field(part.start, around, &format!("{part_field}.start"))?,
                input::field(part.end, around, &format!("{part_field}.end"))?,
            ),
        };
        if span.start() <= at && at < span.end() {
            Ok(span)
        } else {
            Err(out_of_range(at_field))
        }
    }

    /// Та часть, в которой предмет искали прежде, насколько она есть в нынешнем видео. `None` — кончилось оно раньше кадра, на котором предмет обвели.
    pub fn same_part(&self, known: &TrackedObject) -> Option<TimeSpan> {
        let (was, drawn_at) = (known.path().span(), known.drawn_at());
        // Единственный кадр пути конца не знает, и предмет ищут до конца видео.
        let end = was.end().min(self.length);
        (drawn_at < end).then(|| TimeSpan::new(was.start().min(drawn_at), end))
    }

    /// Вход каждой службы, которая ищет в этом файле. Пропал он или стал другим — это перемена; не видео — следить не за чем.
    pub fn input(document: &Project, source: MediaId) -> Option<(String, u64)> {
        let source = document.media_source(source)?;
        let print = print_of(&(source.color().profile(), source.is_still()));
        Some(("picture".to_owned(), print))
    }
}

/// Какое видео смотрели последние поиски: повторяют их, только если оно прежнее. Копия — та же память.
#[derive(Clone, Default)]
pub(super) struct SeenFootage(Arc<Mutex<VecDeque<(JobId, ContentMark)>>>);

impl SeenFootage {
    /// Не настройка: повторяют поиск сразу после него, а строка здесь стоит два числа.
    const REMEMBERED: usize = 64;

    fn list(&self) -> MutexGuard<'_, VecDeque<(JobId, ContentMark)>> {
        // Под замком только список: паника соседа его не портит.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn seen_by(&self, job: JobId) -> Option<ContentMark> {
        let list = self.list();
        list.iter().find(|own| own.0 == job).map(|own| own.1)
    }

    /// Работа `job` берётся за этот файл. Она повторяет `repeats` — тогда видео в нём обязано быть тем же, что смотрела та. Ходит на диск.
    pub fn look_at(
        &self,
        file: &Path,
        media: MediaId,
        (job, repeats): (JobId, Option<JobId>),
    ) -> Result<(), Refusal> {
        let mark = ContentMark::at(file);
        if let Some(before) = repeats {
            let before = self.seen_by(before);
            // Та не успела посмотреть — сказать, прежнее ли оно, некому.
            if before.is_none() || before != mark {
                return Err(file_changed(media));
            }
        }
        if let Some(mark) = mark {
            let mut list = self.list();
            if list.len() == Self::REMEMBERED {
                list.pop_front();
            }
            list.push_back((job, mark));
        }
        Ok(())
    }
}

/// Файл, каким он был перед счётом. Проект подмены на диске не замечает: путь тот же, а видео уже другое, и половина найденного была бы не о нём.
#[derive(Clone)]
pub(super) struct Witnessed {
    file: PathBuf,
    media: MediaId,
    /// `None` — файла нет или диск о нём не говорит. Почему он не открылся, скажет тот, кто его откроет.
    stamp: Option<FileStamp>,
}

impl Witnessed {
    pub fn before(file: &Path, media: MediaId) -> Self {
        Self {
            file: file.to_owned(),
            media,
            stamp: FileStamp::at(file),
        }
    }

    /// Тот ли он и теперь. Ходит на диск.
    pub fn is_same(&self) -> Result<(), Refusal> {
        if FileStamp::at(&self.file) == self.stamp {
            return Ok(());
        }
        Err(file_changed(self.media))
    }
}

/// В файле уже не то видео, в котором обводили.
fn file_changed(media: MediaId) -> Refusal {
    let refusal = Refusal::new(RefusalCode::NotAllowedHere);
    let refusal = refusal.because(reasons::MEDIA_FILE_CHANGED);
    refusal.with("media", media.name())
}

pub(super) fn out_of_range(field: &str) -> Refusal {
    let refusal = Refusal::new(RefusalCode::OutOfRange);
    refusal.because(VALUE_OUT_OF_RANGE).in_field(field)
}

/// Отпечаток, который и после перезапуска тот же.
pub(super) fn print_of(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}
