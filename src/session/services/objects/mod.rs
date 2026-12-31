//! Предметы на картинке: где они на каждом кадре.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`known_paths`] | Память о том, что нашли идущие поиски |
//! | [`seeking`] | Кто ищет и чем он связан с работой |
//! | [`networks`] | Какие нейросети помогают и как часто |
//!
//! Кадры, вложения сетей и маски живут в видеопамяти. Сюда приходят только числа: рамка на каждом кадре.
mod known_paths;
pub mod networks;
mod seeking;

pub use known_paths::KnownPaths;
#[cfg(test)]
pub(in crate::session) use seeking::{Seek, Seeking};

use kernel::Waker;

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
