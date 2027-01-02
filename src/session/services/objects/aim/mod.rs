//! Что лежит под точкой кадра и что с этим сделать.
//!
//! | Модуль | Что в нём |
//! | --- | --- |
//! | [`attach`] | `tracking.attach`: ставит клип рядом с лицом или предметом, а эффект ограничивает ими |
//! | [`eye`] | Кто смотрит на кадр |
//! | [`seen_on`] | На той ли ещё картинке увидели цель |
//! | [`target`] | Что под точкой: лицо, предмет или поверхность |
//! | [`beside`] | Как встать возле цели |
//!
//! Под рукой, пока мышь не отпустили, на кадр смотрит само окно: подсветка в проект не идёт. Правила у окна и у служб одни и лежат здесь: какое лицо ближе, что считать фоном,
//! где встаёт титр.
pub mod attach;
pub mod beside;
pub mod eye;
#[cfg(test)]
pub mod fake;
mod seen_on;
pub(super) mod still;
pub mod target;

use crate::model::tracking::WhenHidden;
use beside::DropPlace;
use target::Background;

/// Как человек просил целиться, в миг просьбы.
#[derive(Clone, Debug, PartialEq)]
pub struct Aiming {
    /// Кто меньше, от нуля до единицы, лицом не считается.
    pub least_sure_face: f32,
    /// Имя сети, которая видит поверхности. `None` — первая из каталога.
    pub surfaces: Option<String>,
    pub background: Background,
    /// Где встаёт титр у лица и у предмета.
    pub beside_face: DropPlace,
    pub beside_object: DropPlace,
    /// Просвет до титра в долях его высоты.
    pub gap: f32,
    /// Во сколько раз то, что закрывает лицо, больше самого лица.
    pub cover: f32,
    /// Мягкость края эффекта на лице в долях ширины лица.
    pub feather: f32,
    /// Что делает эффект, пока лица не видно.
    pub hidden_face: WhenHidden,
}
