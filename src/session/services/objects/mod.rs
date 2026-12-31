//! Предметы на картинке: где они на каждом кадре.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`search`] | `tracking.object.search`: находит обведённое на всех кадрах и заводит предмет |
//! | [`repair`] | `tracking.object.repair`: ищет заново плохой кусок пути |
//! | [`path`] | Чтение `tracking.path`: что уже нашли, пока поиск идёт |
//! | [`footage`] | Файл, в котором ищут, и какую его часть смотреть |
//! | [`known_paths`] | Память о том, что нашли идущие поиски |
//! | [`seeking`] | Кто ищет и чем он связан с работой |
//! | [`networks`] | Какие нейросети помогают и как часто |
//!
//! Кадры, вложения сетей и маски живут в видеопамяти. Сюда приходят только числа: рамка на каждом кадре.
mod footage;
mod known_paths;
pub mod networks;
mod path;
pub mod repair;
pub mod search;
mod seeking;
#[cfg(test)]
mod trials;

pub use known_paths::KnownPaths;
#[cfg(test)]
pub(in crate::session) use seeking::{Seek, Seeking};

use super::Served;
use kernel::Waker;

/// Службы этой папки.
pub(super) fn all() -> Vec<Served> {
    vec![Served::by(search::Search), Served::by(repair::Repair)]
}

/// Всё, что этим службам нужно сверх общего: кто ищет предметы и что уже найдено. Копия — о том же самом.
///
/// Умеют они только искать по-настоящему. Подставного ставит `works::fake`, и собирается он лишь с проверками.
#[derive(Clone)]
pub struct Objects {
    seek: seeking::Seek,
    paths: KnownPaths,
}

impl Default for Objects {
    fn default() -> Self {
        Self {
            seek: seeking::on_card(),
            paths: KnownPaths::default(),
        }
    }
}

impl Objects {
    /// То же, но ищет вот этот.
    #[cfg(test)]
    pub(in crate::session) fn sought_by(seek: Seek) -> Self {
        Self {
            seek,
            ..Self::default()
        }
    }

    /// Что нашли идущие поиски.
    pub const fn paths(&self) -> &KnownPaths {
        &self.paths
    }

    /// Кому рассказывать о находках.
    pub fn tells(&self, window: Waker) {
        self.paths.tells(window);
    }
}
