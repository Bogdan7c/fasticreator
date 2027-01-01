//! Предметы на картинке: где они на каждом кадре.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`search`] | `tracking.object.search`: находит обведённое на всех кадрах и заводит предмет |
//! | [`repair`] | `tracking.object.repair`: ищет заново плохой кусок пути |
//! | [`track_again`] | `tracking.object.track_again`: ищет заново весь путь, когда видео подменили |
//! | [`card`] | Есть ли на чём считать: отказ видеокарты и её появление приходят в любом порядке |
//! | [`claims`] | Кого уже чинят: второй починки того же предмета не берут |
//! | [`path`] | Чтение `tracking.path`: что уже нашли, пока поиск идёт |
//! | [`masks`] | `masks.cut_out` и `tracking.surface.cover`: вырезанные предметы и то, что проходит перед поверхностью |
//! | [`steady`] | `stabilize.study`: как шла камера и куда из-за этого сдвинуть каждый кадр |
//! | [`replaced`] | Ролики, которые заменили посреди работы: когда за них браться снова |
//! | [`matching`] | `color.match`: подгоняет цвет клипа под образец |
//! | [`aim`] | `tracking.attach`: ставит брошенное возле того, что видно в точке кадра |
//! | [`uncut`] | Разрезали ли клип, пока ради него искали |
//! | [`firsts`] | Что было верно, когда о предмете попросили впервые: с этим сверяют повтор |
//! | [`footage`] | Файл, в котором ищут, и какую его часть смотреть |
//! | [`known_paths`] | Память о том, что нашли идущие поиски |
//! | [`seeking`] | Кто ищет и чем он связан с работой |
//! | [`networks`] | Какие нейросети помогают и как часто |
//!
//! Кадры, вложения сетей и маски живут в видеопамяти. Сюда приходят только числа: рамка на каждом кадре.
pub mod aim;
mod card;
mod claims;
mod firsts;
mod footage;
mod known_paths;
pub mod masks;
pub mod matching;
pub mod networks;
mod path;
pub mod repair;
mod replaced;
pub mod search;
mod seeking;
pub mod steady;
pub mod track_again;
#[cfg(test)]
pub(in crate::session) mod trials;
pub mod uncut;

pub use known_paths::KnownPaths;
#[cfg(test)]
pub(in crate::session) use seeking::{Seek, Seeking};

use super::Served;
use crate::engine::cache_gate::CacheGates;
use aim::{Aiming, eye::EyeMeans};
use firsts::Firsts;
use kernel::{ProjectTurn, Waker};
use masks::{MaskMemory, MaskTools, cutting::Cutting};
use matching::ShotMeans;
use networks::Searching;
use std::time::Duration;
use steady::{KnownSteady, SteadyMeans};

/// Службы этой папки.
pub(super) fn all() -> Vec<Served> {
    // Поиск продолжает и то, что начала привязка: память о просьбах у них одна.
    let firsts = Firsts::default();
    let claims = claims::Claims::default();
    let mut all = vec![
        Served::by(search::Search(firsts.clone())),
        Served::by(repair::Repair::sharing(&claims)),
        Served::by(track_again::TrackAgain::sharing(&claims)),
        Served::by(matching::Match),
        Served::by(aim::attach::AttachDropped(firsts)),
    ];
    all.extend(masks::all());
    all.extend(steady::all());
    all
}

/// Кто ищет, вырезает, накрывает, изучает камеру и меряет цвет.
///
/// Обычные делают это по-настоящему. Подставных ставит `works::fake`, и собирается он лишь с проверками.
#[derive(Clone)]
pub struct ObjectMeans {
    seek: seeking::Seek,
    masks: MaskTools,
    steady: SteadyMeans,
    shots: ShotMeans,
    eye: EyeMeans,
}

/// Всё, что этим службам нужно сверх общего: исполнители и что об их работе помнят. Копия — о том же самом.
#[derive(Clone)]
pub struct Objects {
    means: ObjectMeans,
    memory: ObjectMemory,
}

/// Что эти службы помнят: спрашивают об этом и окно в каждом кадре, и программы, поэтому ни диска, ни видеокарты здесь нет. Копия — та же самая.
#[derive(Clone)]
pub struct ObjectMemory {
    paths: KnownPaths,
    masks: MaskMemory,
    steady: KnownSteady,
}

/// Как человек просил искать и вырезать, в миг просьбы.
#[derive(Clone, Debug, PartialEq)]
pub struct ObjectChoices {
    pub searching: Searching,
    pub cutting: Cutting,
    pub aiming: Aiming,
    /// Сколько байт можно занять полке накидок.
    pub shelf_limit: u64,
    /// Как часто смотреть на ролик, который заменили посреди работы.
    pub files_checked_every: Duration,
}

impl Default for ObjectMeans {
    fn default() -> Self {
        Self {
            seek: seeking::on_card(),
            masks: MaskTools::default(),
            steady: steady::on_card(),
            shots: matching::on_card(),
            eye: aim::eye::on_card(),
        }
    }
}

#[cfg(test)]
impl ObjectMeans {
    /// То же, но ищет вот этот.
    pub(in crate::session) fn sought_by(self, seek: Seek) -> Self {
        Self { seek, ..self }
    }

    /// То же, но вырезают и накрывают вот эти.
    pub(crate) fn masked_by(self, masks: MaskTools) -> Self {
        Self { masks, ..self }
    }

    /// То же, но камеру изучает вот этот.
    pub(crate) fn steadied_by(self, steady: SteadyMeans) -> Self {
        Self { steady, ..self }
    }

    /// То же, но цвет планов меряет вот этот.
    pub(crate) fn measured_by(self, shots: ShotMeans) -> Self {
        Self { shots, ..self }
    }

    /// То же, но на кадр смотрит вот этот.
    pub(crate) fn seen_by(self, eye: EyeMeans) -> Self {
        Self { eye, ..self }
    }
}

impl Objects {
    /// `gates` — полки того самого кеша, который чистит уборка. Поэтому службы и собирают там же, где он назван, а исполнители приходят без полок: с чужими они не узнали бы, что
    /// готовое стёрли.
    pub fn new(means: ObjectMeans, gates: &CacheGates) -> Self {
        Self {
            means,
            memory: ObjectMemory {
                paths: KnownPaths::default(),
                masks: MaskMemory::beside(gates),
                steady: KnownSteady::beside(gates),
            },
        }
    }

    /// То же, и помнят о том же, но вырезают и накрывают вот эти.
    #[cfg(test)]
    pub(in crate::session) fn masked_by(self, masks: MaskTools) -> Self {
        let means = self.means.masked_by(masks);
        Self { means, ..self }
    }

    pub const fn memory(&self) -> &ObjectMemory {
        &self.memory
    }
}

impl ObjectMemory {
    /// То, что эти службы помнят о проекте, переходит на этот. Маски и пути поиска называют проект в самом ответе, им переходить незачем.
    pub(in crate::session) fn opens(&self, project: ProjectTurn) {
        self.steady.opens(project);
        self.masks.opens(project);
    }

    /// Как идут маски и накидки.
    pub const fn masks(&self) -> &MaskMemory {
        &self.masks
    }

    /// Как идёт стабилизация и каких краёв кадра ей не хватает.
    pub const fn steady(&self) -> &KnownSteady {
        &self.steady
    }

    /// Что нашли идущие поиски.
    pub const fn paths(&self) -> &KnownPaths {
        &self.paths
    }

    /// Появилась видеокарта: службы, которым её не хватило, снова берутся за дело сами.
    pub fn card_is_here(&self) {
        self.masks.card_is_here();
        self.steady.card_is_here();
    }

    /// Кому рассказывать о находках, о ходе масок и стабилизации.
    pub fn tells(&self, window: Waker) {
        self.masks.tells(&window);
        self.steady.tells(window.clone());
        self.paths.tells(window);
    }
}
