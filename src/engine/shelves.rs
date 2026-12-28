//! Где лежит то, что движок посчитал впрок: очищенный звук и накидки. Всё это кеш: его можно
//! удалить, и он посчитается снова.
use super::{
    cache_care::CacheKind,
    cache_folder::cache_folder,
    cutouts::{CutoutRecipe, Footage},
    smooth_frames::SmoothRecipe,
    solids::KeptShelf,
    sound_graphs::{SoundChoices, SoundGraphs},
    steady_making::ReadyPaths,
};
use crate::model::{mask::MaskObject, media::MediaSource};
#[cfg(test)]
use media_engine::smooth::SmoothLook;
use media_engine::{
    denoise::{CleanShelf, NoiseLook},
    detail::{DetailLook, DetailShelf},
    proxies::{ProxyScale, ProxyShelf},
    smooth::SmoothShelf,
    steady::SteadyShelf,
    timeline::{CutoutShelf, Takes, VeilShelf, VoiceShelf},
};
#[cfg(test)]
use std::path::Path;
use std::{path::PathBuf, sync::Arc};

const VOICES_FOLDER: &str = CacheKind::CleanVoices.folder();
const CUTOUTS_FOLDER: &str = CacheKind::Cutouts.folder();
const VEILS_FOLDER: &str = CacheKind::Covers.folder();
const STEADY_FOLDER: &str = CacheKind::CameraMotion.folder();
const EDGES_FOLDER: &str = CacheKind::Edges.folder();
const SMOOTH_FOLDER: &str = CacheKind::SmoothFrames.folder();
const CLEAN_FOLDER: &str = CacheKind::CleanFootage.folder();
const DETAIL_FOLDER: &str = CacheKind::DetailedFootage.folder();

/// Как улучшают кадры файлов: с другими числами подошли бы другие готовые копии. Обычных чисел движок не
/// держит, их знает тот, у кого лежат настройки человека.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct FootageLooks {
    pub(crate) noise: NoiseLook,
    pub(crate) detail: DetailLook,
    pub(crate) smooth: SmoothRecipe,
}

#[cfg(test)]
impl FootageLooks {
    /// Те же, что в чистых настройках: это сверяет `workspace::tests`.
    pub(crate) fn usual() -> Self {
        Self {
            noise: NoiseLook::default(),
            detail: DetailLook::default(),
            smooth: SmoothRecipe {
                look: SmoothLook::default(),
                shutter: 0.5,
            },
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Shelves {
    pub(crate) voices: VoiceShelf,
    pub(crate) veils: VeilShelf,
    pub(crate) cutouts: CutoutShelf,
    /// Чем вырезать предметы.
    pub(crate) recipe: Arc<CutoutRecipe>,
    /// Пути камеры без тряски, готовые к этой сборке монтажа. Сами они на диске не лежат: их
    /// быстро получают из замеров.
    pub(crate) steadied: ReadyPaths,
    /// Нарисованные плавные кадры и то, как их рисуют.
    pub(crate) smooth: SmoothShelf,
    /// Файлы без шума и то, как их чистят.
    pub(crate) clean: CleanShelf,
    /// Файлы с прибавленными деталями. Размер и качество каждый клип выбирает сам.
    pub(crate) detail: DetailShelf,
    /// Физика, посчитанная впрок или закреплённая за проектом.
    pub(crate) physics: KeptShelf,
    /// Собранные графы звука. На диске они не лежат.
    pub(crate) sounds: SoundGraphs,
}

impl Shelves {
    /// Полки программы. Звук на них считает процессор: у кого есть видеокарта, тот кладёт сюда свою полку графов.
    pub(crate) fn of_system(looks: FootageLooks) -> Self {
        Self {
            voices: VoiceShelf::new(cache_folder(VOICES_FOLDER)),
            veils: VeilShelf::new(cache_folder(VEILS_FOLDER)),
            cutouts: CutoutShelf::new(cache_folder(CUTOUTS_FOLDER)),
            recipe: Arc::default(),
            steadied: ReadyPaths::default(),
            smooth: looks.smooth.shelf(),
            clean: clean_shelf(looks.noise),
            detail: detail_shelf(looks.detail),
            physics: KeptShelf::of_system(),
            sounds: SoundGraphs::on_processor(SoundChoices::default()),
        }
    }

    /// Полки помощника. Настроек он не читает: всё, что в окне выбрал человек, приезжает в задании, и с потерянным
    /// выбором нашлись бы не те готовые копии, что видны в окне.
    pub(crate) fn of_task(
        looks: FootageLooks,
        recipe: CutoutRecipe,
        kept_physics: Option<PathBuf>,
    ) -> Self {
        Self {
            recipe: Arc::new(recipe),
            physics: KeptShelf {
                beside_project: kept_physics,
                ..KeptShelf::of_system()
            },
            ..Self::of_system(looks)
        }
    }

    /// Заказ движку на вырезанный предмет. `None` — у исходника нет файла или предмет не назван.
    pub(crate) fn takes(&self, source: &MediaSource, object: &MaskObject) -> Option<Takes> {
        let footage = Footage {
            source: source.asset_path()?.into(),
            profile: source.color().profile(),
            recipe: self.recipe.clone(),
            shelf: self.cutouts.clone(),
        };
        footage.takes(object)
    }

    /// Все полки в одной папке.
    #[cfg(test)]
    pub(crate) fn within(folder: impl AsRef<Path>) -> Self {
        let folder = folder.as_ref();
        let looks = FootageLooks::usual();
        Self {
            voices: VoiceShelf::new(folder.join(VOICES_FOLDER)),
            veils: VeilShelf::new(folder.join(VEILS_FOLDER)),
            cutouts: CutoutShelf::new(folder.join(CUTOUTS_FOLDER)),
            recipe: Arc::default(),
            steadied: ReadyPaths::default(),
            physics: KeptShelf {
                beside_project: None,
                cache: Some(folder.join(CacheKind::Physics.folder())),
            },
            sounds: SoundGraphs::on_processor(SoundChoices::default()),
            clean: CleanShelf::open(folder.join(CLEAN_FOLDER), looks.noise),
            detail: DetailShelf::open(folder.join(DETAIL_FOLDER), looks.detail),
            smooth: SmoothShelf::open(
                folder.join(SMOOTH_FOLDER),
                looks.smooth.look,
                looks.smooth.shutter,
            ),
        }
    }
}

/// Полка лёгких копий одного размера.
pub(crate) fn proxy_shelf(scale: ProxyScale) -> ProxyShelf {
    ProxyShelf::open(cache_folder(CacheKind::Proxies.folder()), scale)
}

/// Полка файлов, вычищенных так.
pub(crate) fn clean_shelf(look: NoiseLook) -> CleanShelf {
    CleanShelf::open(cache_folder(CLEAN_FOLDER), look)
}

/// Полка файлов с прибавленными деталями.
pub(crate) fn detail_shelf(look: DetailLook) -> DetailShelf {
    DetailShelf::open(cache_folder(DETAIL_FOLDER), look)
}

/// Где лежат нарисованные плавные кадры.
pub(crate) fn smooth_folder() -> PathBuf {
    cache_folder(SMOOTH_FOLDER)
}

/// Где лежат края кадров, достроенные из соседних.
pub(crate) fn edges_folder() -> PathBuf {
    cache_folder(EDGES_FOLDER)
}

/// Где лежат замеры движения камеры и достроенные края. `limit` — сколько байт им можно занять.
pub(crate) fn steady_shelf(limit: u64) -> SteadyShelf {
    SteadyShelf {
        folder: cache_folder(STEADY_FOLDER),
        edges: edges_folder(),
        limit,
    }
}
