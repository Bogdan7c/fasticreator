//! Исходники, файлов которых нет на месте.
//!
//! Помнят не номер источника, а путь, по которому файла не нашли: ветки ищут один и тот же источник в разных местах, а отмена возвращает и
//! прежний путь. На экране потерян тот, чей путь в показанном документе — один из таких.
use crate::{model::ids::MediaId, model::project::Project, project_file::LostFile};

#[derive(Debug, Default)]
pub(super) struct LostFiles {
    known: Vec<LostFile>,
    /// То же глазами показанного документа.
    shown: Vec<MediaId>,
}

impl LostFiles {
    pub fn of(known: Vec<LostFile>, document: &Project) -> Self {
        let mut own = Self {
            known,
            shown: Vec::new(),
        };
        own.look(document);
        own
    }

    pub fn shown(&self) -> &[MediaId] {
        &self.shown
    }

    /// Зовут каждый кадр: пока ничего не потеряно, это ничего не стоит.
    pub fn look(&mut self, document: &Project) {
        self.shown.clear();
        let is_there = |own: &&LostFile| {
            let source = document.media_source(own.media);
            source.is_some_and(|source| source.asset_path() == own.path.as_deref())
        };
        let shown = self.known.iter().filter(is_there);
        self.shown.extend(shown.map(|own| own.media));
    }

    /// По этому пути файл только что прочитали.
    pub fn is_found(&mut self, path: &str) {
        self.known.retain(|own| own.path.as_deref() != Some(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{
            media::{MediaKind, MediaSourceSpec, MediaStreams},
            time::{TICKS_PER_SECOND, Time},
        },
        test_support::DirectEdits as _,
    };

    /// Проект с одним исходником: в каждой ветке его ищут в своём месте.
    fn film(path: &str) -> (Project, MediaId) {
        let mut project = Project::new(Default::default());
        let length = Time::from_ticks(TICKS_PER_SECOND);
        let spec = MediaSourceSpec::new("talk.mp4", MediaStreams::only(MediaKind::Video), length);
        let media = project.add_source(spec.with_path(path)).unwrap();
        (project, media)
    }

    /// Нашли файл в одной ветке — в другой, где путь прежний, он по-прежнему потерян. Вернулся на своё место — найден везде.
    #[test]
    fn a_file_is_lost_where_its_path_leads_nowhere() {
        let (shown, media) = film("/gone/talk.mp4");
        let (aside, _) = film("/found/talk.mp4");
        let known = vec![LostFile {
            media,
            path: Some("/gone/talk.mp4".into()),
        }];
        let mut lost = LostFiles::of(known, &shown);
        assert_eq!(lost.shown(), [media]);
        lost.is_found("/found/talk.mp4");
        lost.look(&shown);
        assert_eq!(lost.shown(), [media], "в этой ветке его не находили");
        lost.look(&aside);
        assert!(lost.shown().is_empty());
        lost.look(&shown);
        assert_eq!(lost.shown(), [media], "отмена возвращает и пропажу");
        lost.is_found("/gone/talk.mp4");
        lost.look(&shown);
        assert!(lost.shown().is_empty());
    }
}
