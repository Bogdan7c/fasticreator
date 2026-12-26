//! Общие painter-примитивы Fasticreator, независимые от документа и приложения.
//! Геометрию передаёт вызывающий widget; крейт не хранит layout или состояние монтажа.

pub mod empty_hint;
pub mod glyph;
pub mod glyph_raster;
pub mod glyphs;
pub mod icons;
pub mod import_tile;
pub mod logo;
pub mod panel_surface;
mod pixel_fit;
pub mod timeline_icons;
