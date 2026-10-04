//! Значки как таблицы штрихов: форма задаётся данными, а не кодом рисования.
//!
//! Зачем таблицы. Значки сверяются с эталоном по пикселям, поэтому их форма — это набор
//! измеренных чисел. Данные легко править, проверять тестами без окна (значок непустой и не
//! выходит за свою рамку) и сравнивать с эталоном автоматически. Код рисования один на все
//! значки и не знает, что именно он рисует.
//!
//! Координаты — в точках внутри рамки значка, начало в левом верхнем углу рамки. Точка `(0, 0)`
//! — левый верхний угол левого верхнего пикселя, центр пикселя лежит в `(0.5, 0.5)`.
//!
//! Рисование. Значок растеризуется один раз на каждую плотность пикселей в маску покрытия
//! ([`crate::glyph_raster`]) и выводится готовой картинкой, привязанной к физическим пикселям.
//! Так сглаживание не зависит от токенизатора линий egui, а форма остаётся векторной и
//! чёткой при любом масштабе интерфейса.

use egui::emath::GuiRounding;
use egui::{
    Color32, ColorImage, Context, Id, Painter, Pos2, Rect, TextureHandle, TextureOptions, Vec2,
};

use crate::glyph_raster::{arc_points, pad_pixels};

/// Точка в координатах рамки значка.
pub type Pt = (f32, f32);

/// Один штрих или заливка значка.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Part {
    /// Отрезок между двумя точками.
    Line(Pt, Pt),
    /// Ломаная без замыкания.
    Path(&'static [Pt]),
    /// Замкнутая обводка многоугольника.
    Outline(&'static [Pt]),
    /// Дуга окружности; углы в градусах от оси X, растут по часовой стрелке (ось Y вниз).
    Arc {
        /// Центр окружности.
        center: Pt,
        /// Радиус окружности.
        radius: f32,
        /// Начальный угол дуги.
        from_deg: f32,
        /// Конечный угол дуги.
        to_deg: f32,
    },
    /// Обводка окружности.
    Ring {
        /// Центр окружности.
        center: Pt,
        /// Радиус окружности.
        radius: f32,
    },
    /// Закрашенный круг.
    Disc {
        /// Центр круга.
        center: Pt,
        /// Радиус круга.
        radius: f32,
    },
    /// Обводка прямоугольника со скруглением углов.
    Frame {
        /// Левый верхний угол.
        min: Pt,
        /// Правый нижний угол.
        max: Pt,
        /// Радиус скругления.
        radius: f32,
    },
    /// Закрашенный прямоугольник со скруглением углов.
    Block {
        /// Левый верхний угол.
        min: Pt,
        /// Правый нижний угол.
        max: Pt,
        /// Радиус скругления.
        radius: f32,
    },
    /// Закрашенный многоугольник; может быть вогнутым (правило чётности).
    Fill(&'static [Pt]),
    /// Штрих с собственной толщиной вместо общей толщины значка.
    Thick {
        /// Толщина штриха в точках.
        width: f32,
        /// Штрих, который рисуется этой толщиной.
        part: &'static Part,
    },
    /// Вырез: стирает то, что нарисовано раньше в этой же области (паз, щель, «окно»).
    Cut(&'static Part),
    /// Часть значка, нарисованная приглушённым цветом (пунктир «вырезаемой» стороны и т. п.).
    Faded {
        /// Во сколько раз цвет слабее основного, от 0 до 1.
        alpha: f32,
        /// Приглушаемая часть.
        part: &'static Part,
    },
}

/// Значок: имя, размер рамки, толщина штриха и список штрихов.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// Уникальное имя: по нему кэшируется готовая маска.
    pub name: &'static str,
    /// Ширина рамки значка в точках.
    pub width: f32,
    /// Высота рамки значка в точках.
    pub height: f32,
    /// Толщина линий значка в точках.
    pub stroke: f32,
    /// Штрихи значка в порядке рисования.
    pub parts: &'static [Part],
}

/// Готовая к выводу маска значка в памяти контекста egui.
#[derive(Clone)]
struct CachedMask {
    /// Текстура маски: белый цвет, покрытие в альфа-канале.
    texture: TextureHandle,
    /// Размер текстуры в физических пикселях.
    size: [usize; 2],
}

impl Glyph {
    /// Рамка значка как вектор.
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.width, self.height)
    }

    /// Размер выводимой картинки значка в точках: рамка плюс запас под сглаживание.
    ///
    /// Нужен тестам, которые ищут нарисованный значок среди фигур кадра по размеру.
    pub fn mask_size_points(&self, pixels_per_point: f32) -> Vec2 {
        let pad = 2 * pad_pixels(pixels_per_point);
        Vec2::new(
            ((self.width * pixels_per_point).ceil() as usize + pad) as f32,
            ((self.height * pixels_per_point).ceil() as usize + pad) as f32,
        ) / pixels_per_point
    }

    /// Левый верхний угол рамки, привязанный к целому физическому пикселю.
    ///
    /// Центр кнопки бывает дробным, а линии эталона лежат на пиксельной сетке: без привязки
    /// один и тот же значок выглядел бы по-разному в разных кнопках.
    pub fn origin_for(&self, center: Pos2, pixels_per_point: f32) -> Pos2 {
        (center - self.size() / 2.0).round_to_pixels(pixels_per_point)
    }

    /// Рисует значок: центр рамки совпадает с `center` с точностью до целого пикселя.
    pub fn paint(&self, painter: &Painter, center: Pos2, color: Color32) {
        let pixels_per_point = painter.pixels_per_point();
        let origin = self.origin_for(center, pixels_per_point);
        let mask = self.mask(painter.ctx(), pixels_per_point);
        // Маска шире рамки на целое число пикселей с каждой стороны: сдвигаем её обратно.
        let pad = pad_pixels(pixels_per_point) as f32 / pixels_per_point;
        let size = Vec2::new(mask.size[0] as f32, mask.size[1] as f32) / pixels_per_point;
        painter.image(
            mask.texture.id(),
            Rect::from_min_size(origin - Vec2::splat(pad), size),
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            color,
        );
    }

    /// Достаёт маску значка из памяти контекста или строит её при первом обращении.
    fn mask(&self, context: &Context, pixels_per_point: f32) -> CachedMask {
        let id = Id::new(("fasticut-glyph", self.name, pixels_per_point.to_bits()));
        if let Some(cached) = context.data_mut(|data| data.get_temp::<CachedMask>(id)) {
            return cached;
        }
        let raster = self.rasterize(pixels_per_point);
        // Белый цвет с покрытием в альфе: итоговый цвет даёт тинт при выводе картинки.
        let bytes: Vec<u8> = raster
            .alpha
            .iter()
            .flat_map(|&coverage| [coverage; 4])
            .collect();
        let size = [raster.width, raster.height];
        let image = ColorImage::from_rgba_premultiplied(size, &bytes);
        // Ближайший сосед: маска выводится один к одному, без размытия между пикселями.
        let texture = context.load_texture(self.name, image, TextureOptions::NEAREST);
        let cached = CachedMask { texture, size };
        context.data_mut(|data| data.insert_temp(id, cached.clone()));
        cached
    }

    /// Лежат ли все точки значка внутри рамки с допуском на толщину линии.
    pub fn is_within_frame(&self) -> bool {
        let slack = self.stroke.max(1.0);
        self.points().into_iter().all(|(x, y)| {
            (-slack..=self.width + slack).contains(&x)
                && (-slack..=self.height + slack).contains(&y)
        })
    }

    /// Все точки значка в координатах рамки: нужны проверкам границ.
    pub fn points(&self) -> Vec<Pt> {
        let mut all = Vec::new();
        for part in self.parts {
            collect_points(part, &mut all);
        }
        all
    }
}

/// Добавляет характерные точки штриха к общему списку.
fn collect_points(part: &Part, all: &mut Vec<Pt>) {
    match *part {
        Part::Line(a, b) => all.extend([a, b]),
        Part::Path(points) | Part::Outline(points) | Part::Fill(points) => {
            all.extend(points.iter().copied());
        }
        Part::Arc {
            center,
            radius,
            from_deg,
            to_deg,
        } => all.extend(arc_points(center, radius, from_deg, to_deg)),
        Part::Ring { center, radius } | Part::Disc { center, radius } => all.extend([
            (center.0 - radius, center.1 - radius),
            (center.0 + radius, center.1 + radius),
        ]),
        Part::Frame { min, max, .. } | Part::Block { min, max, .. } => all.extend([min, max]),
        Part::Faded { part, .. } | Part::Thick { part, .. } | Part::Cut(part) => {
            collect_points(part, all);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: Glyph = Glyph {
        name: "sample",
        width: 12.0,
        height: 12.0,
        stroke: 1.5,
        parts: &[
            Part::Line((1.0, 1.0), (11.0, 1.0)),
            Part::Arc {
                center: (6.0, 6.0),
                radius: 4.0,
                from_deg: 0.0,
                to_deg: 180.0,
            },
        ],
    };

    /// Все точки примера лежат внутри рамки с допуском на толщину линии.
    #[test]
    fn sample_points_stay_inside_the_frame() {
        assert!(SAMPLE.is_within_frame());
    }

    /// Значок с точкой далеко за рамкой отвергается проверкой границ.
    #[test]
    fn point_far_outside_the_frame_is_reported() {
        let glyph = Glyph {
            parts: &[Part::Line((0.0, 0.0), (40.0, 0.0))],
            ..SAMPLE
        };
        assert!(!glyph.is_within_frame());
    }

    /// Рамка привязывается к целому физическому пикселю при любом масштабе.
    #[test]
    fn origin_snaps_to_physical_pixels() {
        for ppp in [1.0, 1.25, 1.5] {
            let origin = SAMPLE.origin_for(Pos2::new(33.3, 47.7), ppp);
            for coordinate in [origin.x, origin.y] {
                let physical = coordinate * ppp;
                assert!(
                    (physical - physical.round()).abs() < 1e-3,
                    "{coordinate} не на пикселе при ppp {ppp}"
                );
            }
        }
    }

    /// Точки faded-штриха учитываются проверкой границ так же, как обычного.
    #[test]
    fn faded_part_points_are_collected() {
        const FADED: Glyph = Glyph {
            name: "faded",
            width: 4.0,
            height: 4.0,
            stroke: 1.0,
            parts: &[Part::Faded {
                alpha: 0.5,
                part: &Part::Line((0.0, 0.0), (90.0, 0.0)),
            }],
        };
        assert!(!FADED.is_within_frame());
    }

    /// Маска строится один раз на плотность: повторный запрос берёт её из кэша контекста.
    #[test]
    fn mask_is_cached_per_pixels_per_point() {
        let context = Context::default();
        let first = SAMPLE.mask(&context, 1.0);
        let second = SAMPLE.mask(&context, 1.0);
        assert_eq!(first.texture.id(), second.texture.id());
        let zoomed = SAMPLE.mask(&context, 1.5);
        assert_ne!(first.texture.id(), zoomed.texture.id());
        assert!(zoomed.size[0] > first.size[0]);
    }
}
