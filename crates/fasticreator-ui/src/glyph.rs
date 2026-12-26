//! Значок как данные: ломаные на поле 24×24, один код рисования на весь набор.
//!
//! Маска строится один раз на каждый размер и плотность пикселей ([`crate::glyph_raster`]) и
//! выводится картинкой, привязанной к физическим пикселям. Поэтому один значок одинаков во всех
//! кнопках и остаётся чётким при любом масштабе интерфейса.

use egui::emath::GuiRounding;
use egui::{Color32, ColorImage, Context, Id, Painter, Pos2, Rect, TextureHandle, TextureOptions};

use crate::glyph_raster::PAD_PIXELS;

/// Точка поля значка: начало слева сверху, ось Y вниз.
pub type Pt = (f32, f32);

/// Сторона поля, на котором нарисован набор.
pub const FIELD: f32 = 24.0;

/// Одна линия значка.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Contour {
    /// Ломаная с двумя концами.
    Open(&'static [Pt]),
    /// Ломаная, где последняя точка соединена с первой.
    Closed(&'static [Pt]),
}

impl Contour {
    pub const fn points(&self) -> &'static [Pt] {
        match self {
            Self::Open(points) | Self::Closed(points) => points,
        }
    }

    /// Отрезки ломаной. Одна точка даёт отрезок нулевой длины: обводка превращает его в кружок.
    pub fn segments(&self) -> impl Iterator<Item = (Pt, Pt)> + '_ {
        let points = self.points();
        let count = match self {
            Self::Open(_) if points.len() > 1 => points.len() - 1,
            Self::Open(_) | Self::Closed(_) => points.len(),
        };
        (0..count).map(move |index| (points[index], points[(index + 1) % points.len()]))
    }
}

/// Линии значка из набора.
#[derive(Debug, PartialEq)]
pub struct Glyph {
    /// Имя файла в наборе.
    pub name: &'static str,
    pub contours: &'static [Contour],
}

/// Как значок закрашен.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Finish {
    /// Только линии.
    Outline,
    /// Линии и всё, что внутри них.
    Filled,
}

/// Значок кнопки: линии набора и то, как они закрашены.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Icon {
    pub glyph: &'static Glyph,
    pub finish: Finish,
}

#[derive(Clone)]
struct CachedMask {
    texture: TextureHandle,
    side: usize,
}

impl Icon {
    pub const fn outline(glyph: &'static Glyph) -> Self {
        Self {
            glyph,
            finish: Finish::Outline,
        }
    }

    pub const fn filled(glyph: &'static Glyph) -> Self {
        Self {
            glyph,
            finish: Finish::Filled,
        }
    }

    /// Имя текстуры значка: по нему тесты узнают значок среди фигур кадра.
    pub fn texture_name(&self) -> String {
        let finish = match self.finish {
            Finish::Outline => "outline",
            Finish::Filled => "filled",
        };
        format!("icon-{}-{finish}", self.glyph.name)
    }

    /// Рисует значок во всю короткую сторону `area`, по её середине.
    pub fn paint(&self, painter: &Painter, area: Rect, color: Color32) {
        let pixels_per_point = painter.pixels_per_point();
        let size = area.width().min(area.height());
        if size <= 0.0 {
            return;
        }
        let mask = self.mask(painter.ctx(), size, pixels_per_point);
        painter.image(
            mask.texture.id(),
            mask_rect(area.center(), mask.side, pixels_per_point),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            color,
        );
    }

    fn mask(&self, context: &Context, size: f32, pixels_per_point: f32) -> CachedMask {
        let key = (self.glyph.name, self.finish);
        let scale = (size.to_bits(), pixels_per_point.to_bits());
        let id = Id::new(("fasticreator-icon", key, scale));
        if let Some(cached) = context.data_mut(|memory| memory.get_temp::<CachedMask>(id)) {
            return cached;
        }
        let raster = self.rasterize(size, pixels_per_point);
        // Белый цвет с покрытием в альфе: цвет темы накладывается при выводе.
        let bytes: Vec<u8> = raster
            .alpha
            .iter()
            .flat_map(|&coverage| [coverage; 4])
            .collect();
        let image = ColorImage::from_rgba_premultiplied([raster.side; 2], &bytes);
        // Маска выводится пиксель в пиксель, сглаживать её второй раз нельзя.
        let texture = context.load_texture(self.texture_name(), image, TextureOptions::NEAREST);
        let cached = CachedMask {
            texture,
            side: raster.side,
        };
        context.data_mut(|memory| memory.insert_temp(id, cached.clone()));
        cached
    }
}

/// Место маски со стороной `side` физических пикселей: середина в `center`, края на сетке пикселей.
fn mask_rect(center: Pos2, side: usize, pixels_per_point: f32) -> Rect {
    let size = egui::Vec2::splat(side as f32 / pixels_per_point);
    Rect::from_min_size(
        (center - size / 2.0).round_to_pixels(pixels_per_point),
        size,
    )
}

/// Сторона поля значка в физических пикселях, без запаса маски.
pub(crate) fn field_pixels(size: f32, pixels_per_point: f32) -> usize {
    ((size * pixels_per_point).round() as usize).max(1)
}

/// Сторона всей маски.
pub(crate) fn mask_pixels(size: f32, pixels_per_point: f32) -> usize {
    field_pixels(size, pixels_per_point) + 2 * PAD_PIXELS
}

#[cfg(test)]
mod tests {
    use super::*;

    static CROSS: Glyph = Glyph {
        name: "test-cross",
        contours: &[
            Contour::Open(&[(5.0, 12.0), (19.0, 12.0)]),
            Contour::Open(&[(12.0, 5.0), (12.0, 19.0)]),
        ],
    };

    #[test]
    fn icon_sits_on_the_pixel_grid_and_in_the_middle_of_its_place() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for size in [12.0, 14.0, 16.0, 20.0] {
                // Кнопка со стороной 28 на любой строке экрана.
                let center = Pos2::new(314.0, 47.0).round_to_pixels(scale);
                let rect = mask_rect(center, mask_pixels(size, scale), scale);
                for edge in [rect.left(), rect.top(), rect.right(), rect.bottom()] {
                    let physical = edge * scale;
                    assert!((physical - physical.round()).abs() < 1e-3, "{size} {scale}");
                }
                let shift = (rect.center() - center) * scale;
                assert!(shift.abs().max_elem() <= 0.501, "{size} {scale}: {shift}");
            }
        }
        // Чётный размер в чётной кнопке стоит ровно посередине.
        let rect = mask_rect(Pos2::new(14.0, 14.0), mask_pixels(16.0, 1.0), 1.0);
        assert_eq!(rect.center(), Pos2::new(14.0, 14.0));
    }

    #[test]
    fn mask_is_built_once_per_size_scale_and_finish() {
        let context = Context::default();
        let texture = |icon: Icon, size, scale| icon.mask(&context, size, scale).texture.id();
        let icon = Icon::outline(&CROSS);
        assert_eq!(texture(icon, 16.0, 1.0), texture(icon, 16.0, 1.0));
        assert_ne!(texture(icon, 16.0, 1.0), texture(icon, 20.0, 1.0));
        assert_ne!(texture(icon, 16.0, 1.0), texture(icon, 16.0, 1.5));
        let filled = Icon::filled(&CROSS);
        assert_ne!(texture(icon, 16.0, 1.0), texture(filled, 16.0, 1.0));
    }

    #[test]
    fn painted_icon_reaches_the_frame_in_the_asked_color() {
        let context = Context::default();
        let icon = Icon::outline(&CROSS);
        let area = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::Vec2::splat(28.0));
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            icon.paint(
                &ui.painter().with_clip_rect(area),
                area.shrink(6.0),
                Color32::RED,
            );
            // Пустому месту рисовать нечего.
            icon.paint(ui.painter(), Rect::NOTHING, Color32::GREEN);
        });
        // Видеокарты в проверке нет: принимать текстуры некому.
        output.textures_delta.clear();
        let icons: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .collect();
        assert_eq!(icons.len(), 1);
        assert!(icons[0].vertices.iter().all(|v| v.color == Color32::RED));
        assert_eq!(icons[0].calc_bounds().center(), area.center());
    }
}
