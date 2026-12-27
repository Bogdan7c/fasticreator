//! Сколько ждать прибавления деталей: выбранным качеством и другим. Точная сеть считает минутами и часами, и узнать
//! об этом надо до того, как её включили.
use super::{EditorApp, Job, stopwatch::Timing};
use crate::app::window_controller::SeenVersion;
use crate::{engine::detail_pace::DetailPace, model::ids::ClipId, state::enhance::DetailWaits};
use media_engine::{
    copies::CopyPart,
    detail::{DetailLook, DetailPart, DetailQuality},
    timeline::PixelSize,
};
use std::path::Path;

/// Для чего считали в прошлый раз.
#[derive(Clone, Copy, PartialEq)]
struct Basis {
    clip: ClipId,
    version: SeenVersion,
    /// Сколько раз менялся готовый материал.
    edition: u64,
    look: DetailLook,
}

pub(in crate::app) struct DetailWait {
    pace: DetailPace,
    /// Сколько труда и сколько запусков осталось выделенному клипу, в порядке [`DetailQuality::ALL`].
    left: Option<(Basis, [Left; 2])>,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct Left {
    /// Труд одного куска.
    effort: f64,
    parts: u32,
}

impl DetailWait {
    pub(in crate::app) const fn new(pace: DetailPace) -> Self {
        Self { pace, left: None }
    }

    /// Замер, которого проверка окна сама сделать не может: видеокарты у неё нет.
    #[cfg(test)]
    pub(in crate::app) fn learn_for_test(&mut self, effort: f64, work: std::time::Duration) {
        self.pace.learn(effort, work, std::time::Duration::ZERO);
    }
}

impl EditorApp {
    /// Кусок готов: по нему узнают скорость видеокарты.
    pub(super) fn learn_detail_pace(&mut self, part: &DetailPart, timing: Timing) {
        if let Some(effort) = self.detail_effort(&part.source, part.look) {
            self.detail_wait
                .pace
                .learn(effort, timing.work, timing.start);
        }
    }

    /// Сколько ещё прибавлять детали выделенному клипу.
    pub(super) fn detail_waits(&mut self) -> DetailWaits {
        let Some(left) = self.detail_left() else {
            return DetailWaits::default();
        };
        // Сделанную часть начатого куска ждать уже не надо.
        let begun = self.cache_desk.running.as_ref().and_then(|running| {
            let Job::Detail(part, _) = &running.job else {
                return None;
            };
            Some((part.clone(), running.watch.timing(), running.progress))
        });
        // Первый же кусок говорит о скорости ещё до того, как кончится.
        if let Some((part, Some(timing), _)) = &begun
            && let Some(effort) = self.detail_effort(&part.source, part.look)
        {
            let pace = &mut self.detail_wait.pace;
            pace.guess(effort, timing.work, timing.start);
        }
        let wait = |place: usize| {
            let Left { effort, parts } = left[place];
            let own = begun.as_ref();
            let own = own.filter(|(part, ..)| part.look.quality == DetailQuality::ALL[place]);
            let done = own.map_or(0.0, |(.., progress)| f64::from(*progress));
            self.detail_wait
                .pace
                .wait(effort, (f64::from(parts) - done).max(0.0))
        };
        DetailWaits {
            fast: wait(0),
            best: wait(1),
        }
    }

    /// Что осталось сделать каждым качеством. Куски считают, только когда что-то сменилось: у часового клипа их тысячи.
    fn detail_left(&mut self) -> Option<[Left; 2]> {
        let clip = self.selected_clip()?;
        let parts = self.detail.parts_of(clip)?;
        let shelf = &self.playback.shelves().detail;
        let look = parts.first()?.look;
        let basis = Basis {
            clip,
            version: self.controller.seen_version(),
            edition: shelf.edition(),
            look,
        };
        let known = self.detail_wait.left.filter(|(known, _)| *known == basis);
        if let Some((_, left)) = known {
            return Some(left);
        }
        let source = &parts.first()?.source;
        let mut left = [Left::default(); 2];
        for (left, quality) in left.iter_mut().zip(DetailQuality::ALL) {
            let look = DetailLook { quality, ..look };
            let lacking = parts.iter().filter(|part| {
                !shelf.has(&CopyPart {
                    look,
                    ..(*part).clone()
                })
            });
            *left = Left {
                effort: self.detail_effort(source, look)?,
                parts: u32::try_from(lacking.count()).unwrap_or(u32::MAX),
            };
        }
        self.detail_wait.left = Some((basis, left));
        Some(left)
    }

    /// Труд одного куска.
    fn detail_effort(&self, file: &Path, look: DetailLook) -> Option<f64> {
        let document = self.controller.document();
        let source = document
            .media_sources()
            .iter()
            .find(|source| source.asset_path().map(Path::new) == Some(file))?;
        let size = source.frame_size()?;
        let original = PixelSize {
            width: size.width(),
            height: size.height(),
        };
        Some(look.effort(original, source.frame_rate()?.ratio().as_f64()))
    }
}
