//! Какими прочитали файлы открытого проекта и не сменились ли они с тех пор.
//!
//! Сам файл узнаёт наблюдатель ([`Followed`](super::pages::followed::Followed)), а здесь помнят, о каком из его состояний говорит документ. Запись библиотеки узнают по её ревизии: у неё она одна на все
//! ветки, где запись стоит, и новая после каждого чтения.
use crate::{
    file_watch::{Standing, Stood},
    model::time::Time,
};
use document::{file_stamp::FileStamp, model::media::MediaContentKey};
use kernel::ProjectTurn;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Память одна на программу. Копия — та же самая.
#[derive(Clone, Default)]
pub struct KnownFiles(Arc<Mutex<Known>>);

#[derive(Default)]
struct Known {
    project: Option<ProjectTurn>,
    files: HashMap<PathBuf, SeenFile>,
    /// После какой перемены файла прочитали то, что сказано в этой записи библиотеки.
    read: HashMap<(MediaContentKey, PathBuf), u64>,
    /// Сколько материала в файле на самом деле. В документе его бывает больше: столько, сколько берут клипы.
    lengths: HashMap<MediaContentKey, Time>,
}

#[derive(Default)]
struct SeenFile {
    stamp: Option<FileStamp>,
    /// Его не было на месте. Вернувшийся читают заново, даже если с виду он прежний: пока его не было, о нём успели узнать, что его нет.
    was_away: bool,
    /// Сколько раз он становился другим.
    changes: u64,
}

impl SeenFile {
    /// О нём ещё ничего не слышали.
    const fn is_unheard(&self) -> bool {
        self.stamp.is_none() && !self.was_away
    }

    fn look(&mut self, now: Standing) {
        match now {
            Standing::Here(stamp) => {
                let is_other = self.stamp.is_some_and(|known| known != stamp);
                if is_other || self.was_away {
                    self.changes += 1;
                }
                self.stamp = Some(stamp);
                self.was_away = false;
            }
            Standing::Gone | Standing::NotAFile => self.was_away = true,
        }
    }
}

impl KnownFiles {
    fn known(&self) -> MutexGuard<'_, Known> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// У каких записей файл с тех пор другой: после которой перемены его пора прочесть. Порядок тот же. `stood` — каким файл застали и каким он стоит; `None` — на него ещё не смотрели. Пропавший
    /// файл не читают: программы часто пишут новый, убрав прежний, и вернуться он может через миг.
    pub(super) fn changed<'a>(
        &self,
        project: ProjectTurn,
        sources: &[(MediaContentKey, &'a Path)],
        stood: impl Fn(&'a Path) -> Option<Stood>,
    ) -> Vec<Option<u64>> {
        let mut known = self.known();
        if known.project != Some(project) {
            // Номера в другом проекте свои.
            *known = Known {
                project: Some(project),
                ..Known::default()
            };
        }
        let Known { files, read, .. } = &mut *known;
        // За остальными следили и до этого проекта или этой записи: каким такой файл стоит сейчас, таким его и прочитали.
        let awaited = sources.iter().map(|(_, path)| *path);
        let awaited = awaited.filter(|path| files.get(*path).is_some_and(SeenFile::is_unheard));
        let awaited: HashSet<&Path> = awaited.collect();
        // Сперва новые записи: их прочитали только что, раньше перемены, которую увидят сейчас.
        for (content, path) in sources {
            let changes = files.entry((*path).to_owned()).or_default().changes;
            read.entry((*content, (*path).to_owned()))
                .or_insert(changes);
        }
        let mut now = HashMap::new();
        for (_, path) in sources {
            now.entry(*path).or_insert_with(|| {
                let stood = stood(path)?;
                if let Some(file) = files.get_mut(*path) {
                    // Ждали первого взгляда, а файл после него уже сменился: прочитали-то прежний.
                    if awaited.contains(path) {
                        file.look(stood.first);
                    }
                    file.look(stood.now);
                }
                Some(stood.now)
            });
        }
        let changed = sources.iter().map(|(content, path)| {
            let changes = files.get(*path)?.changes;
            let read = *read.get(&(*content, (*path).to_owned()))?;
            let is_here = matches!(now.get(path), Some(Some(Standing::Here(_))));
            (is_here && changes > read).then_some(changes)
        });
        changed.collect()
    }

    /// Которая по счёту перемена этого файла была последней.
    pub(super) fn changes_of(&self, path: &Path) -> u64 {
        self.known().files.get(path).map_or(0, |own| own.changes)
    }

    /// Запись библиотеки говорит теперь о файле, каким он стал после этой перемены. `length` — сколько в нём материала.
    pub(super) fn is_read(
        &self,
        content: MediaContentKey,
        path: &Path,
        (changes, length): (u64, Option<Time>),
    ) {
        let mut known = self.known();
        known.read.insert((content, path.to_owned()), changes);
        known.lengths.extend(length.map(|length| (content, length)));
    }

    /// Заметили ли, что файла нет на месте.
    #[cfg(test)]
    pub fn misses(&self, path: &Path) -> bool {
        self.known().files.get(path).is_some_and(|own| own.was_away)
    }

    /// Сколько материала нашли в файле. `None` — его не перечитывали, и верно сказанное в документе.
    pub(super) fn length_of(&self, content: MediaContentKey) -> Option<Time> {
        self.known().lengths.get(&content).copied()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::model::{
        media::{MediaKind, MediaSourceSpec, MediaStreams},
        project::Project,
    };
    use crate::test_support::{DirectEdits as _, TempDir};

    /// Записи об одном файле: одна о прежнем, другую прочитали позже.
    fn records(path: &Path) -> [MediaContentKey; 2] {
        let mut film = Project::new(Default::default());
        let mut record = || {
            let streams = MediaStreams::only(MediaKind::Audio);
            let spec = MediaSourceSpec::new("voice", streams, Time::from_ticks(9));
            let media = film.add_source(spec.with_path(path.to_str().unwrap()));
            film.media_source(media.unwrap()).unwrap().content_key()
        };
        [record(), record()]
    }

    #[test]
    fn a_file_is_read_once_after_each_change() {
        let folder = TempDir::new("known-files");
        let path = folder.file("voice.wav");
        let [first, second] = records(&path);
        let write = |text: &str| {
            std::fs::write(&path, text).unwrap();
            Standing::Here(FileStamp::at(&path).unwrap())
        };
        let known = KnownFiles::default();
        let ask = |records: &[MediaContentKey], now| {
            let sources: Vec<_> = records.iter().map(|own| (*own, path.as_path())).collect();
            let stood = Stood { first: now, now };
            known.changed(ProjectTurn::FIRST, &sources, |_| Some(stood))
        };
        let whole = write("whole");
        assert_eq!(ask(&[first], whole), [None], "так его и прочитали");
        // Пропал на миг — не читают и о прежнем не забывают.
        assert_eq!(ask(&[first], Standing::Gone), [None]);
        let other = write("another one");
        assert_eq!(ask(&[first], other), [Some(1)]);
        assert_eq!(ask(&[first], other), [Some(1)], "ещё не прочитали");
        // Вторую запись завели уже по новому.
        assert_eq!(ask(&[first, second], other), [Some(1), None]);
        known.is_read(first, &path, (1, Some(Time::from_ticks(5))));
        assert_eq!(ask(&[first, second], other), [None, None]);
        assert_eq!(known.length_of(first), Some(Time::from_ticks(5)));
        assert_eq!(known.length_of(second), None);
        // Перемена, которую застали вместе с новой записью, случилась уже после неё.
        let third = write("the third one of them");
        assert_eq!(ask(&[first, second], third), [Some(2), Some(2)]);
        assert_eq!(known.changes_of(&path), 2);
        // Диск отключали: с виду файл прежний.
        known.is_read(first, &path, (2, None));
        assert_eq!(ask(&[first], Standing::Gone), [None]);
        assert_eq!(ask(&[first], third), [Some(3)]);
    }

    /// О первом взгляде услышали поздно: машина была занята, и файл успел смениться. Прочитали прежний, и новый ещё читать.
    #[test]
    fn a_change_right_after_the_first_look_is_not_lost() {
        let folder = TempDir::new("known-files-late");
        let path = folder.file("voice.wav");
        let [record, _] = records(&path);
        let write = |text: &str| {
            std::fs::write(&path, text).unwrap();
            Standing::Here(FileStamp::at(&path).unwrap())
        };
        let (former, now) = (write("whole"), write("another one"));
        let late = Stood { first: former, now };
        let sources = [(record, path.as_path())];
        let ask =
            |known: &KnownFiles, stood| known.changed(ProjectTurn::FIRST, &sources, |_| stood);
        let known = KnownFiles::default();
        assert_eq!(ask(&known, None), [None]);
        assert_eq!(ask(&known, Some(late)), [Some(1)]);
        // За файлом следили и раньше, а запись о нём завели уже по новому: прежний вид к ней не относится.
        let fresh = KnownFiles::default();
        assert_eq!(ask(&fresh, Some(late)), [None]);
        assert_eq!(ask(&fresh, Some(late)), [None]);
    }
}
