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
#[cfg(any(test, feature = "test-support"))]
use media_engine::smooth::SmoothLook;
use media_engine::{
    denoise::{CleanShelf, NoiseLook},
    detail::{DetailLook, DetailShelf},
    proxies::{ProxyScale, ProxyShelf},
    smooth::SmoothShelf,
    steady::SteadyShelf,
    timeline::{CutoutShelf, Takes, VeilShelf, VoiceShelf},
};
#[cfg(any(test, feature = "test-support"))]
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
pub struct FootageLooks {
    pub noise: NoiseLook,
    pub detail: DetailLook,
    pub smooth: SmoothRecipe,
}

impl Shelves {
    /// Те же полки после того, как файлы с готовой физикой столько раз подвели помощника посреди дела. Испорченный файл помнят и второй раз не берут. А тот, которого не отдаёт диск, порченым не
    /// назван и нашёлся бы снова и снова: дальше падения считают сами.
    #[must_use]
    pub(crate) fn after_let_downs(&self, let_downs: usize) -> Self {
        /// Одного раза хватает, чтобы испорченный назвали испорченным.
        const TRUSTED: usize = 1;
        let mut own = self.clone();
        if let_downs > TRUSTED {
            own.physics = KeptShelf::default();
        }
        own
    }
}

#[cfg(any(test, feature = "test-support"))]
impl FootageLooks {
    /// Те же, что в чистых настройках: это сверяет `workspace::tests`.
    pub fn usual() -> Self {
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
pub struct Shelves {
    pub voices: VoiceShelf,
    pub veils: VeilShelf,
    pub cutouts: CutoutShelf,
    /// Чем вырезать предметы.
    pub recipe: Arc<CutoutRecipe>,
    /// Пути камеры без тряски, готовые к этой сборке монтажа. Сами они на диске не лежат: их
    /// быстро получают из замеров.
    pub steadied: ReadyPaths,
    /// Нарисованные плавные кадры и то, как их рисуют.
    pub smooth: SmoothShelf,
    /// Файлы без шума и то, как их чистят.
    pub clean: CleanShelf,
    /// Файлы с прибавленными деталями. Размер и качество каждый клип выбирает сам.
    pub detail: DetailShelf,
    /// Физика, закреплённая за проектом.
    pub physics: KeptShelf,
    /// Собранные графы звука. На диске они не лежат.
    pub sounds: SoundGraphs,
}

impl Shelves {
    /// Полки программы. Звук на них считает процессор: у кого есть видеокарта, тот кладёт сюда свою полку графов.
    pub fn of_system(looks: FootageLooks) -> Self {
        Self {
            voices: VoiceShelf::new(cache_folder(VOICES_FOLDER)),
            veils: VeilShelf::new(cache_folder(VEILS_FOLDER)),
            cutouts: CutoutShelf::new(cache_folder(CUTOUTS_FOLDER)),
            recipe: Arc::default(),
            steadied: ReadyPaths::default(),
            smooth: looks.smooth.shelf(),
            clean: clean_shelf(looks.noise),
            detail: detail_shelf(looks.detail),
            physics: KeptShelf::default(),
            sounds: SoundGraphs::on_processor(SoundChoices::default()),
        }
    }

    /// Файлы, по которым считали впрок, могли смениться: что для них готово, полки узнают заново. Читает папки, но не сейчас, а когда спросят.
    pub fn forget_files(&self) {
        self.smooth.look_again();
        self.clean.look_again();
        self.detail.look_again();
    }

    /// Те же полки, но кадры файлов улучшают так, как просят сейчас. Работа, которой полки уже отданы, доделывается по-прежнему.
    pub fn improving(mut self, looks: FootageLooks) -> Self {
        if self.clean.look() != looks.noise {
            self.clean = self.clean.with_look(looks.noise);
        }
        if self.detail.look() != looks.detail {
            self.detail = self.detail.with_look(looks.detail);
        }
        if SmoothRecipe::of(&self.smooth) != looks.smooth {
            self.smooth = looks.smooth.shelf();
        }
        self
    }

    /// Те же полки, но предметы вырезаны так, как просят сейчас: по рецепту находят их маски.
    #[must_use]
    pub fn cutting_by(mut self, recipe: CutoutRecipe) -> Self {
        if *self.recipe != recipe {
            self.recipe = Arc::new(recipe);
        }
        self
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
            physics: KeptShelf::beside(kept_physics),
            ..Self::of_system(looks)
        }
    }

    /// Заказ движку на вырезанный предмет. `None` — у исходника нет файла или предмет не назван.
    pub fn takes(&self, source: &MediaSource, object: &MaskObject) -> Option<Takes> {
        let footage = Footage {
            source: source.asset_path()?.into(),
            profile: source.color().profile(),
            recipe: self.recipe.clone(),
            shelf: self.cutouts.clone(),
        };
        footage.takes(object)
    }

    /// Все полки в одной папке.
    #[cfg(any(test, feature = "test-support"))]
    pub fn within(folder: impl AsRef<Path>) -> Self {
        let folder = folder.as_ref();
        let looks = FootageLooks::usual();
        Self {
            voices: VoiceShelf::new(folder.join(VOICES_FOLDER)),
            veils: VeilShelf::new(folder.join(VEILS_FOLDER)),
            cutouts: CutoutShelf::new(folder.join(CUTOUTS_FOLDER)),
            recipe: Arc::default(),
            steadied: ReadyPaths::default(),
            physics: KeptShelf::default(),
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
pub fn proxy_shelf(scale: ProxyScale) -> ProxyShelf {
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
pub fn steady_shelf(limit: u64) -> SteadyShelf {
    SteadyShelf {
        folder: cache_folder(STEADY_FOLDER),
        edges: edges_folder(),
        limit,
    }
}
