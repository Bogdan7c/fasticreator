//! Каким стоит каждый файл монтажа.
//!
//! Путь содержимого не называет: человек переписал ролик под прежним именем, и открытый раньше читатель показывал бы то, чего на диске больше нет. Поэтому вместе с монтажом приходит
//! номер содержимого каждого файла. Сменился номер — открытое по этому пути закрывают. Сам движок за диском не следит и номеров не раздаёт: это дело того, кто собирает монтаж.
use std::{
    collections::{BTreeMap, HashMap},
    fmt,
    path::{Path, PathBuf},
    sync::Arc,
};

/// Номер содержимого каждого файла. Копия — указатель: одни и те же номера лежат у монтажа и у всех вложенных в него.
#[derive(Clone, Default)]
pub struct FileContents(Arc<BTreeMap<PathBuf, u64>>);

impl FileContents {
    pub fn of(files: impl IntoIterator<Item = (PathBuf, u64)>) -> Self {
        Self(Arc::new(files.into_iter().collect()))
    }
}

/// Отпечатки готовых кадров складываются из отладочных записей, а номер содержимого живёт, пока открыт проект: в отпечаток на диске ему нельзя.
impl fmt::Debug for FileContents {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("FileContents")
    }
}

/// Какими файлы видел тот, кто держит их открытыми.
#[derive(Debug, Default)]
pub struct SeenContents {
    last: FileContents,
    known: HashMap<PathBuf, u64>,
}

impl SeenContents {
    /// Файлы, которые с прошлого вопроса стали другими. Тот, что встретился впервые, другим не считается: открыть его раньше было некому.
    pub fn replaced(&mut self, now: &FileContents) -> Vec<PathBuf> {
        if Arc::ptr_eq(&self.last.0, &now.0) {
            return Vec::new();
        }
        self.last = now.clone();
        let mut replaced = Vec::new();
        for (path, content) in now.0.iter() {
            match self.known.get_mut(path) {
                Some(known) if known == content => {}
                Some(known) => {
                    *known = *content;
                    replaced.push(path.clone());
                }
                None => {
                    self.known.insert(path.clone(), *content);
                }
            }
        }
        replaced
    }
}

/// Один ли из переписанных файлов `path`.
pub(crate) fn is_among(replaced: &[PathBuf], path: &Path) -> bool {
    replaced.iter().any(|own| own == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_replaced_once_and_only_when_it_was_known() {
        let (song, film) = (PathBuf::from("/song.wav"), PathBuf::from("/film.mp4"));
        let mut seen = SeenContents::default();
        let first = FileContents::of([(song.clone(), 1)]);
        assert!(seen.replaced(&first).is_empty());
        let both = FileContents::of([(song.clone(), 1), (film.clone(), 7)]);
        assert!(seen.replaced(&both).is_empty());
        // Ролик из монтажа ушёл и вернулся уже другим: открытый читатель мог его дождаться.
        assert!(seen.replaced(&first).is_empty());
        let later = FileContents::of([(song, 1), (film.clone(), 8)]);
        assert_eq!(seen.replaced(&later), [film]);
        assert!(seen.replaced(&later).is_empty());
        assert_eq!(format!("{later:?}"), format!("{first:?}"));
    }
}
