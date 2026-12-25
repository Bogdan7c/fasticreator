//! Маленькие картинки текста: название шрифта, набранное им самим, и плитка стиля титра.
//!
//! Картинка считается один раз и дальше живёт текстурой интерфейса. За кадр считается не
//! больше отведённого времени: длинный список шрифтов появляется без рывков.
mod picture;

use crate::model::text::TextStyle;
use egui::{ColorImage, Context, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2};
use lettering::{Alignment, Coverage, Fonts, LetterStyle, Outlines, Room, TextBlock};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

/// Время на новые картинки за кадр. В тестах картинки нужны все сразу.
const FRAME_BUDGET: Duration = if cfg!(test) {
    Duration::MAX
} else {
    Duration::from_millis(5)
};
/// Больше названий сразу на экране не бывает; список просматривают и забывают.
const KEPT_NAMES: usize = 400;
/// Готовые стили вместе со своими помещаются с запасом.
const KEPT_STYLES: usize = 200;
/// Где в строке стоит линия букв, доля высоты.
const NAME_BASELINE: f32 = 0.7;
/// Строка не переносится, какой бы длинной ни была.
const ONE_LINE: f32 = 1e6;

#[derive(Default)]
struct Cache {
    outlines: Outlines,
    names: HashMap<NameKey, TextureHandle>,
    styles: Vec<(StyleKey, TextureHandle)>,
    /// Номер прохода интерфейса и время, уже потраченное в нём.
    spent: (u64, Duration),
}

#[derive(PartialEq, Eq, Hash)]
struct NameKey {
    family: String,
    /// Размер картинки и букв в пикселях экрана.
    size: [usize; 2],
    letters: u32,
    fonts: u64,
}

#[derive(PartialEq)]
struct StyleKey {
    style: TextStyle,
    size: [usize; 2],
    fonts: u64,
}

impl Cache {
    fn of(context: &Context) -> Arc<Mutex<Self>> {
        let id = egui::Id::new("letter-art");
        context.data_mut(|kept| kept.get_temp_mut_or_default::<Arc<Mutex<Self>>>(id).clone())
    }

    /// Рисует картинку, если на неё осталось время кадра.
    fn within_budget<T>(
        &mut self,
        context: &Context,
        paint: impl FnOnce(&mut Self) -> T,
    ) -> Option<T> {
        let pass = context.cumulative_pass_nr();
        if self.spent.0 != pass {
            self.spent = (pass, Duration::ZERO);
        }
        if self.spent.1 >= FRAME_BUDGET {
            // Остальное — в следующем кадре.
            context.request_repaint();
            return None;
        }
        let started = Instant::now();
        let picture = paint(self);
        self.spent.1 += started.elapsed();
        Some(picture)
    }
}

fn pixels(painter: &Painter, size: Vec2) -> [usize; 2] {
    let scale = painter.ctx().pixels_per_point();
    [size.x, size.y].map(|side| (side * scale).ceil().max(1.0) as usize)
}

fn show(painter: &Painter, rect: Rect, texture: &TextureHandle, tint: egui::Color32) {
    let whole = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    painter.image(texture.id(), rect, whole, tint);
}

/// Пишет название шрифта им самим: слева в `rect`, буквами высотой `letters`.
pub fn font_name(painter: &Painter, rect: Rect, family: &str, letters: f32, color: egui::Color32) {
    let context = painter.ctx();
    let cache = Cache::of(context);
    let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
    let size = pixels(painter, rect.size());
    let letters = (letters * context.pixels_per_point()).round();
    let key = NameKey {
        family: family.to_owned(),
        size,
        letters: letters as u32,
        fonts: Fonts::shared().generation(),
    };
    if let Some(texture) = cache.names.get(&key) {
        show(painter, rect, texture, color);
        return;
    }
    let image = cache.within_budget(context, |cache| {
        name_image(&mut cache.outlines, family, size, letters)
    });
    let Some(image) = image else {
        return;
    };
    let texture = context.load_texture("font-name", image, TextureOptions::LINEAR);
    show(painter, rect, &texture, color);
    if cache.names.len() >= KEPT_NAMES {
        cache.names.clear();
    }
    cache.names.insert(key, texture);
}

fn name_image(
    outlines: &mut Outlines,
    family: &str,
    [width, height]: [usize; 2],
    letters: f32,
) -> ColorImage {
    let set = Fonts::shared().typeset(&TextBlock {
        text: family.to_owned(),
        style: LetterStyle {
            family: family.to_owned(),
            weight: 400,
            italic: false,
            size: letters,
            spacing: 0.0,
        },
        parts: Vec::new(),
        alignment: Alignment::Left,
        line_spacing: 1.0,
        room: Room::Wrap(ONE_LINE),
        digits: Default::default(),
    });
    let baseline = set.lines.first().map_or(0.0, |line| line.baseline);
    // Линия букв у всех строк одна, какие бы поля ни были у шрифта.
    let top = (height as f32 * NAME_BASELINE).round() - baseline;
    let shot = Coverage::of(&set, outlines, (width, height), 1.0, [0.0, top]);
    let white = |level: &f32| egui::Color32::from_white_alpha((level * 255.0).round() as u8);
    ColorImage::new([width, height], shot.levels.iter().map(white).collect())
}

/// Рисует образец текста `sample` в стиле `style` посередине `rect`.
pub fn style_sample(painter: &Painter, rect: Rect, style: &TextStyle, sample: &str) {
    let context = painter.ctx();
    let cache = Cache::of(context);
    let mut cache = cache.lock().unwrap_or_else(PoisonError::into_inner);
    let size = pixels(painter, rect.size());
    let fonts = Fonts::shared().generation();
    let known = cache
        .styles
        .iter()
        .position(|(key, _)| key.size == size && key.fonts == fonts && key.style == *style);
    let index = match known {
        Some(index) => index,
        None => {
            let image = cache.within_budget(context, |cache| {
                picture::style_image(&mut cache.outlines, style, sample, size)
            });
            let Some(image) = image else {
                return;
            };
            if cache.styles.len() >= KEPT_STYLES {
                cache.styles.clear();
            }
            let texture = context.load_texture("title-style", image, TextureOptions::LINEAR);
            let key = StyleKey {
                style: style.clone(),
                size,
                fonts,
            };
            cache.styles.push((key, texture));
            cache.styles.len() - 1
        }
    };
    let white = egui::Color32::from_white_alpha(u8::MAX);
    show(painter, rect, &cache.styles[index].1, white);
}
