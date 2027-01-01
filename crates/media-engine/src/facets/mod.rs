//! Поверхности кадра: что плоское лежит под точкой и где у него углы.
//!
//! Две сети смотрят на кадр по-разному. Одна видит наклон и расстояние, но не знает, где кончается
//! вещь, лежащая на столе. Другая вырезает вещь по точке, но не знает её наклона. Вместе они дают
//! прямоугольник в пространстве, а видимые на картинке края ставят его углы точно.
//!
//! | Модуль | За что отвечает |
//! | --- | --- |
//! | `space` | Стрелки в пространстве и плоскость |
//! | `scene` | Рельеф кадра и угол объектива, найденный по нему |
//! | `patch` | Участок кадра клетками: очистить от мусора, оставить связное |
//! | `plane` | Ровный участок вокруг точки |
//! | `rectangle` | Прямоугольник, который лучше всего накрывает участок, если лежит на плоскости |
//! | `edges` | Прижать стороны к видимым краям |
//! | `finder` | Собрать варианты для одной точки |
//! | `worker` | Работа в фоне: кадр разглядывают один раз, на точки отвечают сразу |
mod edges;
mod finder;
mod patch;
mod plane;
mod rectangle;
mod scene;
mod space;
#[cfg(test)]
mod tests;
mod worker;

pub use worker::{FacetScout, FacetView, Study, facets_at};

use crate::time::MediaTime;
use color::Profile;
use projection::{Point, Quad};
use std::path::PathBuf;

/// Кадр, на котором ищут поверхности.
#[derive(Clone, Debug, PartialEq)]
pub struct FacetOrder {
    pub file: PathBuf,
    /// Профиль съёмки, который назвал владелец.
    pub profile: Option<Profile>,
    pub at: MediaTime,
    /// Папка модели, которая видит рельеф.
    pub relief: PathBuf,
    /// Папка модели, которая вырезает вещи. `None` — видны только ровные участки: вещь, лежащая
    /// вплотную к другой такой же ровной, от неё не отделится.
    pub cutout: Option<PathBuf>,
}

/// Плоская поверхность. Единица длины — ширина картинки, ноль — её середина, y растёт вниз.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facet {
    pub corners: Quad,
    /// Насколько она похожа на прямоугольник, от нуля до единицы.
    pub fit: f64,
}

/// Что лежит под одной точкой.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facets {
    /// От маленькой к большой: этикетка, потом вся коробка.
    pub found: Vec<Facet>,
    /// Номер самой правдоподобной.
    pub likely: usize,
}

impl Facets {
    pub fn likely(&self) -> Option<&Facet> {
        self.found.get(self.likely)
    }
}

/// Точка в долях сторон картинки → в единицах [`Facet`]. `aspect` — высота, делённая на ширину.
fn centered([x, y]: Point, aspect: f64) -> Point {
    [x - 0.5, (y - 0.5) * aspect]
}

/// И обратно.
fn shared([x, y]: Point, aspect: f64) -> Point {
    [x + 0.5, y / aspect + 0.5]
}
