//! Края кадров, которые достраивают из соседних: что из них не вышло и как идут дела у остальных.
//!
//! Чего не хватает прямо сейчас, знает стабилизация ([`KnownSteady`](crate::session::services::objects::steady::KnownSteady)): пока путь не придуман, неизвестно и это. Она же считает путь заново, когда
//! пришло всё недостающее: с краями картинку приближают меньше.
use media_engine::{films::FilmFormat, steady::EdgePart};
use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Копия — та же самая память.
#[derive(Clone, Default)]
pub struct KnownEdges(Arc<Mutex<Edges>>);

#[derive(Default)]
struct Edges {
    /// Чем пишут. `None` — ещё не выбрано.
    format: Option<FilmFormat>,
    /// Что не вышло и каким форматом. Второй раз тем же не пишут: итог был бы прежним.
    failed: Vec<(EdgePart, FilmFormat)>,
}

/// Как дела у нескольких кусков.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EdgesTally {
    pub ready: usize,
    /// Чего ещё нет, но будет.
    pub waiting: Vec<EdgePart>,
    /// Что не вышло.
    pub failed: usize,
    /// У скольких просьб пути ещё нет: каких краёв не хватает им, неизвестно.
    pub undecided: usize,
}

impl KnownEdges {
    fn edges(&self) -> MutexGuard<'_, Edges> {
        // Правки здесь неделимы: упавший хозяин памяти не портит.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Чем пишут теперь.
    pub(super) fn writes_with(&self, format: FilmFormat) {
        self.edges().format = Some(format);
    }

    pub(super) fn lost(&self, part: &EdgePart, format: FilmFormat) {
        self.edges().failed.push((part.clone(), format));
    }

    /// Кеш очистили или сменился проект: неудачи забываются.
    pub(super) fn forget(&self) {
        self.edges().failed.clear();
    }

    /// Файл переписали: не вышло у прежнего, а с новым ещё не пробовали.
    pub(super) fn file_is_replaced(&self, file: &Path) {
        self.edges().failed.retain(|(part, _)| part.source != file);
    }

    /// Как дела у кусков `wanted`, если не хватает `lacking`.
    pub fn tally(&self, wanted: &[EdgePart], lacking: &[EdgePart]) -> EdgesTally {
        let edges = self.edges();
        let missing = wanted.iter().filter(|part| lacking.contains(part));
        let (failed, waiting): (Vec<_>, Vec<_>) = missing.partition(|part| edges.has_failed(part));
        EdgesTally {
            ready: wanted.len() - waiting.len() - failed.len(),
            failed: failed.len(),
            waiting: waiting.into_iter().cloned().collect(),
            undecided: 0,
        }
    }
}

impl Edges {
    fn has_failed(&self, part: &EdgePart) -> bool {
        let mut failed = self.failed.iter();
        failed.any(|(lost, with)| lost == part && Some(*with) == self.format)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(number: u32) -> EdgePart {
        EdgePart {
            source: "/street.mp4".into(),
            profile: None,
            number,
        }
    }

    /// Не вышло одним форматом — другим пробуют. Кеш очистили — пробуют снова и тем же.
    #[test]
    fn a_failure_belongs_to_its_format() {
        let known = KnownEdges::default();
        let (wanted, lacking) = ([part(0), part(1), part(2)], [part(0), part(1)]);
        let waiting = || known.tally(&wanted, &lacking).waiting;
        known.writes_with(FilmFormat::Hevc);
        known.lost(&part(0), FilmFormat::Hevc);
        let told = EdgesTally {
            ready: 1,
            waiting: vec![part(1)],
            failed: 1,
            undecided: 0,
        };
        assert_eq!(known.tally(&wanted, &lacking), told);
        known.writes_with(FilmFormat::Av1);
        assert_eq!(waiting(), lacking);
        known.writes_with(FilmFormat::Hevc);
        known.forget();
        assert_eq!(waiting(), lacking);
    }

    /// Переписанному файлу прежняя неудача не помеха, а остальным она остаётся.
    #[test]
    fn a_rewritten_file_is_tried_again() {
        let known = KnownEdges::default();
        let other = EdgePart {
            source: "/yard.mp4".into(),
            ..part(0)
        };
        let all = [part(0), other.clone()];
        known.writes_with(FilmFormat::Hevc);
        all.iter().for_each(|own| known.lost(own, FilmFormat::Hevc));
        known.file_is_replaced(&part(0).source);
        let told = known.tally(&all, &all);
        assert_eq!((told.waiting, told.failed), (vec![part(0)], 1));
    }
}
