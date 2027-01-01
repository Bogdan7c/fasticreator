//! Память раскладки: как клипы уже встали в другой кадр.
//!
//! Шаг ползунка меняет один клип, а разложить монтаж заново приходится дважды: чтобы понять правку, сделанную на глаз, и чтобы показать, что вышло.
//! Поэтому помнят, из какого клипа что получилось. Снимки документа делят неизменённое, и ответ «это тот же клип» стоит сравнения указателей.
//!
//! Помнят только клипы, которые стоят сами по себе ([`Clip::stands_alone`]). Место остальных зависит от соседей, предметов в кадре, звука или чужого
//! содержимого: их раскладывают каждый раз, и ответы служб на вопросы о них спрашивают там же, где и раньше.
use super::FrameFormat;
use crate::model::{
    ids::ClipId,
    media::MediaLibrary,
    project::{Clip, ClipContent, Project},
    settings::ProjectSettings,
};
use lettering::Fonts;
use std::{
    collections::{HashMap, VecDeque},
    fmt,
    sync::{Arc, Mutex, PoisonError},
};

/// Сколько форматов держат разложенными. На картинку предел не влияет: забытое разложат заново, а каждый лишний — это второй монтаж в памяти.
const KEPT: usize = 2;

/// Раскладки, свежие впереди. Память общая у всех копий набора знаний: правка и чтение после неё раскладывают одно и то же.
#[derive(Clone, Default)]
pub(in crate::model) struct Layouts(Arc<Mutex<VecDeque<Layout>>>);

#[derive(Clone)]
struct Layout {
    grounds: Grounds,
    clips: Arc<LaidClips>,
}

pub(super) type LaidClips = HashMap<ClipId, Laid>;

/// Клип до раскладки и после.
#[derive(Clone)]
pub(super) struct Laid {
    /// Каким он лежит в документе.
    pub(super) stored: Clip,
    /// Куда его поставил бы редактор.
    pub(super) auto: Clip,
    /// Где он стоит: поверх посчитанного — поправленное руками.
    pub(super) shown: Clip,
}

/// Всё, кроме самого клипа, от чего зависит место того, кто стоит сам по себе. Сменилось хоть что-нибудь — раскладывают всё.
#[derive(Clone)]
pub(super) struct Grounds {
    format: FrameFormat,
    settings: ProjectSettings,
    /// Размеры файлов.
    media: MediaLibrary,
    /// Поколение шрифтов: ими меряют титры.
    fonts: u64,
}

impl Grounds {
    pub(super) fn of(document: &Project, format: &FrameFormat) -> Self {
        Self {
            format: format.clone(),
            settings: document.settings,
            media: document.media.clone(),
            fonts: Fonts::shared().generation(),
        }
    }

    fn is_same(&self, other: &Self) -> bool {
        self.format == other.format
            && self.settings == other.settings
            && self.fonts == other.fonts
            && self.media.is_same(&other.media)
    }
}

impl Layouts {
    /// Клипы, которые на этих основаниях уже раскладывали.
    pub(super) fn known(&self, grounds: &Grounds) -> Arc<LaidClips> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let known = known.iter().find(|own| own.grounds.is_same(grounds));
        known.map(|own| Arc::clone(&own.clips)).unwrap_or_default()
    }

    /// Запоминает раскладку вместо прежней раскладки того же формата.
    pub(super) fn keep(&self, grounds: Grounds, clips: LaidClips) {
        // Прежняя уходит уже без замка: освобождать тысячи клипов под ним незачем.
        let _former = {
            // Паника соседа память не портит: в ней только готовое.
            let mut known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let format = grounds.format.id;
            let place = known.iter().position(|own| own.grounds.format.id == format);
            let former = match place {
                Some(place) => known.remove(place),
                None if known.len() >= KEPT => known.pop_back(),
                None => None,
            };
            let clips = Arc::new(clips);
            known.push_front(Layout { grounds, clips });
            former
        };
    }
}

impl Clip {
    /// Зависит ли место клипа в другом кадре только от него самого и от [`Grounds`]. О таком клипе и службы ни о чём не спрашивают.
    pub(super) fn stands_alone(&self) -> bool {
        let is_whole = match self.content() {
            ClipContent::Media(_) | ClipContent::Text { .. } | ClipContent::Shape(_) => true,
            // Меряют тем, что внутри, вокруг или в мире, или не меряют вовсе.
            ClipContent::Adjustment
            | ClipContent::Compound(_)
            | ClipContent::Group { .. }
            | ClipContent::Simulation(_)
            | ClipContent::Instrument(_)
            | ClipContent::Matter
            | ClipContent::Force => false,
        };
        is_whole && !self.asks_others() && !self.watches_objects() && !self.asks_physics()
    }
}

/// Память о готовом описанию набора ничего не добавляет.
impl fmt::Debug for Layouts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Layouts")
    }
}
