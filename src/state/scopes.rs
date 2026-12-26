//! Цветовые приборы глазами интерфейса: что нарисовано и что просят нарисовать.
//!
//! Панель и просмотр записывают просьбы, пока рисуют кадр окна. Владелец приборов исполняет их
//! перед следующим и кладёт сюда готовое, поэтому прибор и картинка всегда от одного кадра.
use crate::preferences::scopes::ScopeKind;
use egui::TextureId;
use media_engine::color_range::ColorRange;
use std::collections::BTreeMap;

/// Место, где стоит прибор.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScopePlace {
    /// Номер в панели.
    Panel(usize),
    /// Поверх кадра.
    Picture,
}

/// Просьба нарисовать прибор: что и в сколько точек экрана.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScopeWish {
    pub kind: ScopeKind,
    pub pixels: [u32; 2],
    pub zoom: f32,
}

/// Вид поверх кадра, о котором говорят приборы.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum PictureReading {
    #[default]
    None,
    /// Где потеряны детали.
    Extremes,
    FalseColor,
    /// Места с яркостью или цветом, выделенными на приборе.
    Range(ColorRange),
    /// Место маски, которую правят: остальное затемнено.
    Place,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LostDetail {
    /// Доля чисто белого.
    pub burnt: f32,
    /// Доля чисто чёрного.
    pub crushed: f32,
}

/// Готовое для показа.
#[derive(Debug, Clone, Default)]
pub struct ShownScopes {
    pub traces: BTreeMap<ScopePlace, TextureId>,
    pub lost: Option<LostDetail>,
    /// Цвет кадра под указателем.
    pub probed: Option<[f32; 3]>,
    /// Картинка поверх кадра.
    pub over_picture: Option<TextureId>,
    /// Почему приборов нет, словами для человека.
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct ScopesState {
    pub shown: ShownScopes,
    pub wishes: BTreeMap<ScopePlace, ScopeWish>,
    pub reading: PictureReading,
    /// Сколько точек экрана занимает кадр.
    pub picture_pixels: [u32; 2],
    /// Где указатель стоит на кадре, в долях его сторон.
    pub pointer: Option<[f32; 2]>,
    /// Прибор для ручки, которую сейчас крутят.
    pub adjusting: Option<ScopeKind>,
    /// Из этого выделения просят сделать маску.
    pub mask_wish: Option<ColorRange>,
}

impl ScopesState {
    /// Включает вид, а повторная просьба о нём же возвращает обычный кадр.
    pub fn toggle_reading(&mut self, reading: PictureReading) {
        self.reading = if self.reading == reading {
            PictureReading::None
        } else {
            reading
        };
    }
}
