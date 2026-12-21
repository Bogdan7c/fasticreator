//! Где и какого размера рисовать слой. Чистая арифметика без видеокарты.
use super::passes::{EMPTY_SLOTS, Slots};
use crate::timeline::{PixelSize, VisualStyle};

/// Больше этой стороны промежуточные картинки не делаем: таков предел многих видеокарт.
const MAX_SIDE: f64 = 8192.0;

/// Положение картинки на холсте.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Placement {
    /// Размер картинки, в котором её стоит проявить и обработать.
    pub(super) picture_size: PixelSize,
    /// Сколько пикселей этой картинки приходится на пиксель проекта.
    pub(super) pixels_per_unit: f64,
    /// Строки перевода uv картинки в координаты холста -1..1.
    rows: [[f32; 4]; 2],
    /// Видимая часть картинки: левый верхний и правый нижний углы в uv.
    visible: [f32; 4],
}

impl Placement {
    /// `None` — после кадрирования или масштаба не осталось ни одного пикселя.
    pub(super) fn new(
        source: (f64, f64),
        style: &VisualStyle,
        project: PixelSize,
        output: PixelSize,
    ) -> Option<Self> {
        let project = (f64::from(project.width), f64::from(project.height));
        if source.0 <= 0.0 || source.1 <= 0.0 || project.0 <= 0.0 || project.1 <= 0.0 {
            return None;
        }
        // Картинка целиком помещается в кадр проекта, пропорции сохраняются.
        let fit = (project.0 / source.0).min(project.1 / source.1);
        let fitted = (source.0 * fit, source.1 * fit);
        let visible = [
            crop_edge(style.crop.left, project.0, fitted.0),
            crop_edge(style.crop.top, project.1, fitted.1),
            crop_edge(1.0 - style.crop.right, project.0, fitted.0),
            crop_edge(1.0 - style.crop.bottom, project.1, fitted.1),
        ];
        let size = (fitted.0 * style.scale_x, fitted.1 * style.scale_y);
        if visible[2] <= visible[0] || visible[3] <= visible[1] || size.0 <= 0.0 || size.1 <= 0.0 {
            return None;
        }
        // Проявлять крупнее исходника бессмысленно: деталей не прибавится.
        let on_screen = f64::from(output.width) / project.0;
        let ratio = (style.scale_x.max(style.scale_y) * fit * on_screen)
            .min(1.0)
            .min(MAX_SIDE / source.0.max(source.1));
        let picture_size = PixelSize {
            width: (source.0 * ratio).round().max(1.0) as u32,
            height: (source.1 * ratio).round().max(1.0) as u32,
        };
        let (sin, cos) = style.rotation_degrees.to_radians().sin_cos();
        // Точка uv → пиксели проекта от центра кадра → координаты холста (ось Y вверх).
        let to_canvas = (2.0 / project.0, -2.0 / project.1);
        let row = |horizontal: f64, vertical: f64, offset: f64, scale: f64| {
            let shift = offset - (horizontal + vertical) / 2.0;
            [
                (horizontal * scale) as f32,
                (vertical * scale) as f32,
                (shift * scale) as f32,
                0.0,
            ]
        };
        Some(Self {
            picture_size,
            pixels_per_unit: f64::from(picture_size.width) / fitted.0,
            rows: [
                row(cos * size.0, -sin * size.1, style.offset_x, to_canvas.0),
                row(sin * size.0, cos * size.1, style.offset_y, to_canvas.1),
            ],
            visible: visible.map(|edge| edge as f32),
        })
    }

    pub(super) fn slots(&self, opacity: f64) -> Slots {
        let mut slots = EMPTY_SLOTS;
        slots[0] = self.rows[0];
        slots[1] = self.rows[1];
        slots[2] = self.visible;
        slots[3][0] = opacity.clamp(0.0, 1.0) as f32;
        slots
    }
}

/// Граница кадрирования задана долей рамки проекта, а нужна в долях самой картинки.
fn crop_edge(fraction: f64, frame: f64, fitted: f64) -> f64 {
    let position = fraction * frame - (frame - fitted) / 2.0;
    (position / fitted).clamp(0.0, 1.0)
}

/// Картинка, которая закрывает холст целиком.
pub(super) fn full_canvas_slots() -> Slots {
    let mut slots = EMPTY_SLOTS;
    slots[0] = [2.0, 0.0, -1.0, 0.0];
    slots[1] = [0.0, -2.0, 1.0, 0.0];
    slots[2] = [0.0, 0.0, 1.0, 1.0];
    slots[3][0] = 1.0;
    slots
}

/// Размер картинки титра и число её пикселей на пиксель проекта. Титр рисуется сразу
/// в экранном масштабе, чтобы увеличенные буквы оставались чёткими.
pub(super) fn text_raster(
    style: &VisualStyle,
    project: PixelSize,
    output: PixelSize,
) -> (PixelSize, f64) {
    let width = f64::from(project.width.max(1));
    let height = f64::from(project.height.max(1));
    let wanted = style.scale_x.max(style.scale_y) * f64::from(output.width) / width;
    // Шаг в четверть масштаба: при плавном увеличении буквы не рисуются заново каждый кадр.
    let stepped = (wanted * 4.0).ceil() / 4.0;
    let ratio = stepped.clamp(0.25, (MAX_SIDE / 2.0 / width.max(height)).max(0.25));
    let size = PixelSize {
        width: (width * ratio).round().max(1.0) as u32,
        height: (height * ratio).round().max(1.0) as u32,
    };
    (size, ratio)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Crop;

    const PROJECT: PixelSize = PixelSize {
        width: 1920,
        height: 1080,
    };

    fn canvas_point(placement: &Placement, u: f32, v: f32) -> (f32, f32) {
        let at = |row: [f32; 4]| row[0] * u + row[1] * v + row[2];
        (at(placement.rows[0]), at(placement.rows[1]))
    }

    fn close(actual: (f32, f32), expected: (f32, f32)) {
        assert!(
            (actual.0 - expected.0).abs() < 1e-4 && (actual.1 - expected.1).abs() < 1e-4,
            "{actual:?} != {expected:?}"
        );
    }

    #[test]
    fn matching_aspect_fills_the_canvas_and_vertical_video_gets_pillars() {
        let style = VisualStyle::default();
        let wide = Placement::new((3840.0, 2160.0), &style, PROJECT, PROJECT).unwrap();
        close(canvas_point(&wide, 0.0, 0.0), (-1.0, 1.0));
        close(canvas_point(&wide, 1.0, 1.0), (1.0, -1.0));
        assert_eq!(wide.picture_size, PROJECT);
        let tall = Placement::new((1080.0, 1920.0), &style, PROJECT, PROJECT).unwrap();
        close(canvas_point(&tall, 0.0, 0.0), (-0.316_406, 1.0));
    }

    #[test]
    fn rotation_is_clockwise_and_offset_goes_down() {
        let style = VisualStyle {
            rotation_degrees: 90.0,
            offset_y: 270.0,
            ..VisualStyle::default()
        };
        let square = PixelSize {
            width: 1080,
            height: 1080,
        };
        let placement = Placement::new((100.0, 100.0), &style, square, square).unwrap();
        // Левый верхний угол после поворота по часовой стрелке оказывается справа вверху.
        close(canvas_point(&placement, 0.0, 0.0), (1.0, 0.5));
    }

    #[test]
    fn crop_is_measured_from_the_project_frame() {
        let style = VisualStyle {
            crop: Crop {
                left: 0.5,
                ..Crop::default()
            },
            ..VisualStyle::default()
        };
        let tall = Placement::new((1080.0, 1920.0), &style, PROJECT, PROJECT).unwrap();
        assert!((tall.visible[0] - 0.5).abs() < 1e-6);
        let everything = VisualStyle {
            crop: Crop {
                left: 0.6,
                right: 0.6,
                ..Crop::default()
            },
            ..VisualStyle::default()
        };
        assert!(Placement::new((16.0, 9.0), &everything, PROJECT, PROJECT).is_none());
    }
}
