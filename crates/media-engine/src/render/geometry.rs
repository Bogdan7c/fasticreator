//! Где и какого размера рисовать слой. Чистая арифметика без видеокарты.
use super::passes::{EMPTY_SLOTS, Slots};
use crate::timeline::{PixelSize, VisualStyle};
use projection::{Projection, Quad};

/// Больше этой стороны промежуточные картинки не делаем: таков предел многих видеокарт.
const MAX_SIDE: f64 = 8192.0;

/// Глубина точки, если наклона нет.
const NEAR: [f64; 3] = [0.0, 0.0, 1.0];

/// Точка uv → пиксели проекта от середины картинки размером `size`.
const fn from_uv(size: (f64, f64)) -> Projection {
    Projection::from_rows([
        [size.0, 0.0, -size.0 / 2.0],
        [0.0, size.1, -size.1 / 2.0],
        NEAR,
    ])
}

/// Точка клипа → точка кадра. Обе — от середины, в пикселях проекта.
fn clip_to_frame(style: &VisualStyle) -> Projection {
    let (sin, cos) = style.rotation_degrees.to_radians().sin_cos();
    let placed = Projection::from_rows([
        [cos * style.scale_x, -sin * style.scale_y, style.offset_x],
        [sin * style.scale_x, cos * style.scale_y, style.offset_y],
        NEAR,
    ]);
    placed.then(&style.laid)
}

impl VisualStyle {
    /// Куда в кадре попадает точка клипа `(x, y)`: `[a, b, c, d, e, f]` значит `(a·x + b·y + e, c·x + d·y + f)`.
    /// Перспективу заменяет ближайший к ней наклон у середины клипа.
    pub fn flat_place(&self) -> [f64; 6] {
        let placed = clip_to_frame(self);
        let middle = placed.apply([0.0; 2]);
        let Some(([right, down], [x, y])) = placed.arrows([0.0; 2]).zip(middle) else {
            // Середина ушла за глаз: клипа в кадре нет.
            return [0.0; 6];
        };
        [right[0], down[0], right[1], down[1], x, y]
    }

    /// Тот же вид на своём месте, будто клип не двигали.
    pub fn unmoved(self) -> Self {
        let still = Self::default();
        Self {
            opacity: self.opacity,
            crop: self.crop,
            ..still
        }
    }
}

/// Обратный перевод. `None` — клип сложен в линию и не виден.
fn frame_to_clip(style: &VisualStyle) -> Option<Projection> {
    clip_to_frame(style).back()
}

/// Точка вокруг фигуры → точка фигуры: середина в нуле, поворот снят.
pub(super) fn into_shape([x, y]: [f64; 2], rotation_degrees: f64) -> Projection {
    let (sin, cos) = rotation_degrees.to_radians().sin_cos();
    Projection::from_rows([
        [cos, sin, -(cos * x + sin * y)],
        [-sin, cos, sin * x - cos * y],
        NEAR,
    ])
}

/// Строки перевода для шейдера.
pub(super) fn shader_rows(projection: &Projection) -> [[f32; 4]; 3] {
    projection
        .rows()
        .map(|[x, y, shift]| [x as f32, y as f32, shift as f32, 0.0])
}

/// Во сколько раз клип крупнее исходника там, где он на экране крупнее всего.
fn largest_growth(style: &VisualStyle, frame: (f64, f64)) -> f64 {
    /// Ближний край сильно наклонённого клипа бывает огромным, но виден от него клочок.
    const MOST_OVER_MIDDLE: f64 = 2.0;
    let own = style.scale_x.max(style.scale_y);
    if style.laid == Projection::STILL {
        return own;
    }
    let to_frame = clip_to_frame(style);
    let Some(middle) = to_frame.growth([0.0, 0.0]) else {
        return own;
    };
    let (x, y) = (frame.0 / 2.0, frame.1 / 2.0);
    let corners = [[-x, -y], [x, -y], [x, y], [-x, y]];
    let growths = corners.iter().filter_map(|corner| to_frame.growth(*corner));
    growths
        .fold(middle, f64::max)
        .min(middle * MOST_OVER_MIDDLE)
}

/// Откуда отсчитываются маски на картинке: переводы её uv в точки клипа и в точки кадра.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct MaskSpace {
    pub(super) clip: Projection,
    pub(super) frame: Projection,
}

impl MaskSpace {
    /// Маска рисуется во весь холст, на который лёг клип.
    pub(super) fn on_canvas(style: &VisualStyle, project: PixelSize) -> Self {
        let frame = from_uv(sides(project));
        Self {
            // Клип, сложенный в линию, не рисуется: его маски никто не увидит.
            clip: frame_to_clip(style).map_or(frame, |to_clip| frame.then(&to_clip)),
            frame,
        }
    }

    /// Маска рисуется на самой картинке клипа, до укладки на холст.
    pub(super) fn on_picture(extent: Extent, style: &VisualStyle) -> Self {
        let clip = from_uv(extent.laid);
        Self {
            clip,
            frame: clip.then(&clip_to_frame(style)),
        }
    }

    /// Точка клипа → uv всего кадра.
    pub(super) fn clip_to_canvas(style: &VisualStyle, project: PixelSize) -> Projection {
        let into_uv = from_uv(sides(project)).back();
        into_uv.map_or(Projection::STILL, |into_uv| {
            clip_to_frame(style).then(&into_uv)
        })
    }

    /// Слой эффектов: его картинка — весь кадр, и своего положения у него нет.
    pub(super) fn whole_frame(project: PixelSize) -> Self {
        let frame = from_uv(sides(project));
        Self { clip: frame, frame }
    }
}

/// Картинка клипа и место, которое она занимает в кадре проекта, пока клип не двигали.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Extent {
    /// Свой размер картинки, в её пикселях.
    own: (f64, f64),
    /// Стороны в кадре проекта.
    laid: (f64, f64),
    /// Прямоугольник, от краёв которого отсчитывают обрезку.
    cropped: (f64, f64),
}

impl Extent {
    /// Снятая картинка вписана в кадр материала целиком, пропорции сохраняются.
    pub(super) fn fitted(own: (f64, f64), material_frame: PixelSize) -> Self {
        let frame = sides(material_frame);
        Self {
            own,
            laid: fitted(own, frame),
            cropped: frame,
        }
    }

    /// Стороны в кадре проекта.
    pub(super) const fn sides(&self) -> [f64; 2] {
        [self.laid.0, self.laid.1]
    }

    /// Нарисованное занимает столько места, сколько ему нужно, пусть и больше кадра. Обрезки у него
    /// нет.
    pub(super) const fn drawn(sides: [f64; 2]) -> Self {
        let sides = (sides[0], sides[1]);
        Self {
            own: sides,
            laid: sides,
            cropped: sides,
        }
    }

    /// Стороны в кадре проекта.
    pub(super) const fn laid(self) -> (f64, f64) {
        self.laid
    }
}

fn sides(size: PixelSize) -> (f64, f64) {
    (f64::from(size.width), f64::from(size.height))
}

/// Картинка целиком помещается в кадр проекта, пропорции сохраняются.
fn fitted(source: (f64, f64), project: (f64, f64)) -> (f64, f64) {
    let fit = (project.0 / source.0).min(project.1 / source.1);
    (source.0 * fit, source.1 * fit)
}

/// Положение картинки на холсте.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Placement {
    /// Размер картинки, в котором её стоит проявить и обработать.
    pub(super) picture_size: PixelSize,
    /// Размер, в котором её видно на холсте. Мелкий исходник от увеличения чётче не станет, а край
    /// маски — станет.
    pub(super) screen_size: PixelSize,
    /// Сколько пикселей этой картинки приходится на пиксель проекта.
    pub(super) pixels_per_unit: f64,
    /// Строки перевода uv картинки в координаты холста -1..1, умноженные на глубину, и сама
    /// глубина.
    rows: [[f32; 4]; 3],
    /// Видимая часть картинки: левый верхний и правый нижний углы в uv.
    visible: [f32; 4],
}

impl Placement {
    /// `None` — после кадрирования или масштаба не осталось ни одного пикселя.
    #[cfg(test)]
    pub(super) fn new(
        source: (f64, f64),
        style: &VisualStyle,
        project: PixelSize,
        output: PixelSize,
    ) -> Option<Self> {
        let extent = Extent::fitted(source, project);
        Self::of_sharper(extent, 1.0, style, project, output)
    }

    /// Место картинки, в которой точек по каждой стороне в `sharpness` раз больше: у материала с
    /// прибавленными деталями размер на холсте прежний, а приближать его можно дальше.
    pub(super) fn of_sharper(
        extent: Extent,
        sharpness: f64,
        style: &VisualStyle,
        project: PixelSize,
        output: PixelSize,
    ) -> Option<Self> {
        let (project, source, fitted) = (sides(project), extent.own, extent.laid);
        if source.0 <= 0.0 || source.1 <= 0.0 || project.0 <= 0.0 || project.1 <= 0.0 {
            return None;
        }
        let fit = fitted.0 / source.0;
        let visible = crop_window(style, extent);
        let size = (fitted.0 * style.scale_x, fitted.1 * style.scale_y);
        if visible[2] <= visible[0] || visible[3] <= visible[1] || size.0 <= 0.0 || size.1 <= 0.0 {
            return None;
        }
        // Проявлять крупнее, чем есть точек, бессмысленно: деталей не прибавится.
        let on_screen = f64::from(output.width) / project.0;
        let on_screen = largest_growth(style, project) * fit * on_screen;
        let sized = |ratio: f64| {
            let ratio = ratio.min(MAX_SIDE / source.0.max(source.1));
            PixelSize {
                width: (source.0 * ratio).round().max(1.0) as u32,
                height: (source.1 * ratio).round().max(1.0) as u32,
            }
        };
        let picture_size = sized(on_screen.min(sharpness.max(1.0)));
        // Точка uv → пиксели проекта от центра кадра → координаты холста (ось Y вверх).
        let to_canvas = Projection::from_rows([
            [2.0 / project.0, 0.0, 0.0],
            [0.0, -2.0 / project.1, 0.0],
            NEAR,
        ]);
        let placed = from_uv(fitted).then(&clip_to_frame(style));
        Some(Self {
            picture_size,
            screen_size: sized(on_screen),
            pixels_per_unit: f64::from(picture_size.width) / fitted.0,
            rows: shader_rows(&placed.then(&to_canvas)),
            visible: visible.map(|edge| edge as f32),
        })
    }

    pub(super) fn slots(&self, opacity: f64) -> Slots {
        let mut slots = EMPTY_SLOTS;
        slots[0] = self.rows[0];
        slots[1] = self.rows[1];
        slots[2] = self.visible;
        slots[3][0] = opacity.clamp(0.0, 1.0) as f32;
        slots[4] = self.rows[2];
        slots
    }
}

/// Место картинки на холсте в один миг: из таких складывается смаз движения.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Stand {
    /// Точка uv картинки → пиксели холста от левого верхнего угла.
    to_canvas: Projection,
    /// Видимая часть картинки: левый верхний и правый нижний углы в uv.
    pub(super) visible: [f64; 4],
}

impl Stand {
    /// Весь холст: картинка на нём уже стоит где надо.
    pub(super) fn whole_canvas(project: PixelSize, output: PixelSize) -> Self {
        let (width, height) = sides(project);
        let extent = Extent::drawn([width, height]);
        Self::of(extent, &VisualStyle::default(), project, output)
    }

    pub(super) fn of(
        extent: Extent,
        style: &VisualStyle,
        project: PixelSize,
        output: PixelSize,
    ) -> Self {
        Self {
            to_canvas: from_uv(extent.laid).then(&onto_canvas(style, project, output)),
            visible: crop_window(style, extent),
        }
    }

    /// Углы видимой части. `None` — угол за горизонтом наклонённого слоя или видеть нечего.
    pub(super) fn corners(self) -> Option<[[f64; 2]; 4]> {
        let [left, top, right, bottom] = self.visible;
        if left >= right || top >= bottom {
            return None;
        }
        let corners = Quad([[left, top], [right, top], [right, bottom], [left, bottom]]);
        self.to_canvas.apply_quad(&corners).map(|corners| corners.0)
    }

    /// Строки перевода пикселя холста в uv картинки. `None` — слой сложен в линию.
    pub(super) fn to_picture(self) -> Option<[[f32; 4]; 3]> {
        self.to_canvas.back().map(|back| shader_rows(&back))
    }
}

/// Точка клипа в пикселях проекта от его середины → пиксели холста от левого верхнего угла.
pub(super) fn onto_canvas(
    style: &VisualStyle,
    project: PixelSize,
    output: PixelSize,
) -> Projection {
    let (project, output) = (sides(project), sides(output));
    clip_to_frame(style).then(&Projection::from_rows([
        [output.0 / project.0, 0.0, output.0 / 2.0],
        [0.0, output.1 / project.1, output.1 / 2.0],
        NEAR,
    ]))
}

/// Точка клипа → холст -1..1, вместе с глубиной.
pub(super) fn clip_rows(style: &VisualStyle, project: PixelSize) -> [[f32; 4]; 3] {
    let project = sides(project);
    let to_canvas = Projection::from_rows([
        [2.0 / project.0, 0.0, 0.0],
        [0.0, -2.0 / project.1, 0.0],
        NEAR,
    ]);
    shader_rows(&clip_to_frame(style).then(&to_canvas))
}

/// Видимая после кадрирования часть картинки в её uv.
pub(super) fn crop_window(style: &VisualStyle, extent: Extent) -> [f64; 4] {
    let Extent { laid, cropped, .. } = extent;
    [
        crop_edge(style.crop.left, cropped.0, laid.0),
        crop_edge(style.crop.top, cropped.1, laid.1),
        crop_edge(1.0 - style.crop.right, cropped.0, laid.0),
        crop_edge(1.0 - style.crop.bottom, cropped.1, laid.1),
    ]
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
    slots[4] = [0.0, 0.0, 1.0, 0.0];
    slots
}

/// Холст титра. Обычно он с кадр, а текст, который в кадр не помещается, получает больше: клип могут
/// сдвинуть, и невидимое сейчас станет видно. Титр рисуется сразу в экранном масштабе, чтобы увеличенные
/// буквы оставались чёткими.
///
/// `reach` — на сколько текст с оформлением отходит от середины кадра вправо или влево и вверх или вниз.
pub(super) fn text_room(
    reach: [f64; 2],
    style: &VisualStyle,
    project: PixelSize,
    output: PixelSize,
) -> Room {
    let frame = [f64::from(project.width), f64::from(project.height)];
    if (0..2).all(|axis| reach[axis] * 2.0 <= frame[axis]) {
        let extent = Extent::drawn(frame);
        let (size, pixels_per_unit) = drawn_raster(extent, style, project, output);
        return Room {
            extent,
            size,
            pixels_per_unit,
        };
    }
    // Меньше кадра холст не бывает: буквы могут прилететь и с пустого места.
    let wanted = [0, 1].map(|axis| frame[axis].max(reach[axis] * 2.0));
    drawn_room(wanted, style, project, output)
}

/// Холст нарисованного: фигура бывает и меньше, и больше кадра, титр — не меньше.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    pub(super) extent: Extent,
    pub(super) size: PixelSize,
    pub(super) pixels_per_unit: f64,
}

impl Room {
    /// Точка кадра `frame` на этом холсте: их середины совпадают.
    pub(super) fn place(&self, point: [f64; 2], frame: PixelSize) -> [f32; 2] {
        let (width, height) = self.extent.laid;
        let aside = [
            width - f64::from(frame.width),
            height - f64::from(frame.height),
        ];
        [0, 1].map(|axis| (point[axis] + aside[axis] / 2.0) as f32)
    }
}

/// Холст, на который ложатся `sides` единиц проекта.
///
/// Стороны кратны этому числу точек: пока фигура меняется, холст не меняется каждый кадр. Чётными
/// они нужны и сами по себе: тогда точки холста совпадают с точками кадра, и края не мылятся.
const ROOM_STEP: f64 = 32.0;

pub(super) fn drawn_room(
    wanted: [f64; 2],
    style: &VisualStyle,
    project: PixelSize,
    output: PixelSize,
) -> Room {
    let (_, pixels_per_unit) = drawn_raster(Extent::drawn(wanted), style, project, output);
    let side = |units: f64| {
        let pixels = (units * pixels_per_unit / ROOM_STEP).ceil() * ROOM_STEP;
        pixels.clamp(ROOM_STEP, MAX_SIDE)
    };
    let [width, height] = wanted.map(side);
    Room {
        extent: Extent::drawn([width / pixels_per_unit, height / pixels_per_unit]),
        size: PixelSize {
            width: width as u32,
            height: height as u32,
        },
        pixels_per_unit,
    }
}

/// Холст того, у чего нет края: снег идёт везде, куда смотрит кадр, даже если его середину сдвинули в угол.
pub(super) fn boundless_room(style: &VisualStyle, project: PixelSize, output: PixelSize) -> Room {
    /// Во столько раз поле бывает больше кадра. Дальше у сильно уменьшенного слоя видны края.
    const MOST_FRAMES: f64 = 4.0;
    let frame = [f64::from(project.width), f64::from(project.height)];
    let back = onto_canvas(style, project, output).back();
    let (width, height) = (f64::from(output.width), f64::from(output.height));
    let corners = [[0.0, 0.0], [width, 0.0], [width, height], [0.0, height]];
    // Угол кадра бывает за горизонтом наклонённого слоя: места там нет, и меру задаёт предел.
    let seen = corners.map(|corner| back.as_ref().and_then(|back| back.apply(corner)));
    let wanted = [0, 1].map(|axis| {
        let most = frame[axis] * MOST_FRAMES;
        let reach = seen
            .iter()
            .map(|corner| corner.map_or(most, |at| at[axis].abs() * 2.0));
        reach.fold(0.0, f64::max).min(most)
    });
    drawn_room(wanted, style, project, output)
}

/// То же для картинки со своим местом в кадре.
fn drawn_raster(
    extent: Extent,
    style: &VisualStyle,
    project: PixelSize,
    output: PixelSize,
) -> (PixelSize, f64) {
    let (width, height) = (extent.laid.0.max(1.0), extent.laid.1.max(1.0));
    let on_screen = f64::from(output.width) / f64::from(project.width.max(1));
    let wanted = largest_growth(style, extent.laid) * on_screen;
    // Шаг в четверть масштаба: при плавном увеличении буквы не рисуются заново каждый кадр.
    let stepped = (wanted * 4.0).ceil() / 4.0;
    let ratio = stepped.clamp(0.25, (MAX_SIDE / 2.0 / width.max(height)).max(0.25));
    let size = PixelSize {
        width: (width * ratio).round().max(1.0) as u32,
        height: (height * ratio).round().max(1.0) as u32,
    };
    (size, ratio)
}

/// Размер холста вложенного монтажа с кадром `inner`. Без увеличения точек в нём столько же, сколько
/// на холсте снаружи: составной клип выглядит в точности как его содержимое. Шаг — четверть масштаба,
/// чтобы при плавном увеличении холст не менялся каждый кадр.
pub(super) fn montage_raster(
    style: &VisualStyle,
    inner: PixelSize,
    project: PixelSize,
    output: PixelSize,
) -> PixelSize {
    let on_screen = f64::from(output.width) / f64::from(project.width.max(1));
    let (width, height) = (
        f64::from(inner.width) * on_screen,
        f64::from(inner.height) * on_screen,
    );
    let stepped = (largest_growth(style, sides(inner)) * 4.0).ceil() / 4.0;
    let ratio = stepped.clamp(0.25, (MAX_SIDE / 2.0 / width.max(height)).max(1.0));
    PixelSize {
        width: (width * ratio).round().max(1.0) as u32,
        height: (height * ratio).round().max(1.0) as u32,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::Crop;
    use projection::Quad;

    const PROJECT: PixelSize = PixelSize {
        width: 1920,
        height: 1080,
    };

    fn canvas_point(placement: &Placement, u: f32, v: f32) -> (f32, f32) {
        let [x, y, depth] = placement.rows.map(|row| row[0] * u + row[1] * v + row[2]);
        (x / depth, y / depth)
    }

    fn close(actual: (f32, f32), expected: (f32, f32)) {
        assert!(
            (actual.0 - expected.0).abs() < 1e-4 && (actual.1 - expected.1).abs() < 1e-4,
            "{actual:?} != {expected:?}"
        );
    }

    /// Кадр проекта, у которого правый край ушёл вдаль.
    fn tilted() -> Projection {
        let frame = Quad::upright([0.0, 0.0], [1920.0, 1080.0]);
        let away = [
            [-900.0, -500.0],
            [700.0, -300.0],
            [720.0, 280.0],
            [-880.0, 520.0],
        ];
        Projection::between(&frame, &Quad(away)).unwrap()
    }

    #[test]
    fn a_laid_layer_has_its_corners_on_the_plane_and_enough_pixels() {
        let laid = tilted();
        let style = VisualStyle {
            laid,
            ..VisualStyle::default()
        };
        let source = (3840.0, 2160.0);
        let placement = Placement::new(source, &style, PROJECT, PROJECT).unwrap();
        close(
            canvas_point(&placement, 1.0, 0.0),
            (700.0 / 960.0, 300.0 / 540.0),
        );
        close(
            canvas_point(&placement, 0.0, 1.0),
            (-880.0 / 960.0, -520.0 / 540.0),
        );
        // Середина в перспективе сдвинута к дальнему краю, а не лежит посередине углов.
        let middle = canvas_point(&placement, 0.5, 0.5).0;
        assert!(middle > -90.0 / 960.0 + 0.05, "{middle}");
        // Ближний край крупнее обычного: ему нужно больше точек, чем кадру без наклона.
        assert!(placement.picture_size.width > PROJECT.width);
        assert!(placement.picture_size.width <= PROJECT.width * 2);
        let text = text_room([0.0; 2], &style, PROJECT, PROJECT).size;
        assert!(text.width > PROJECT.width);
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

    /// Приближённый клип с прибавленными деталями проявляют крупнее: иначе они пропали бы.
    #[test]
    fn a_sharper_picture_is_drawn_larger_only_when_it_is_close() {
        let near = VisualStyle {
            scale_x: 2.0,
            scale_y: 2.0,
            ..VisualStyle::default()
        };
        let size = (1920.0, 1080.0);
        let width = |sharpness, style: &VisualStyle| {
            let extent = Extent::fitted(size, PROJECT);
            let placement = Placement::of_sharper(extent, sharpness, style, PROJECT, PROJECT);
            placement.unwrap().picture_size.width
        };
        assert_eq!(width(1.0, &near), 1920);
        assert_eq!(width(2.0, &near), 3840);
        assert_eq!(width(2.0, &VisualStyle::default()), PROJECT.width);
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

    /// Маска клипа и маска на его картинке обязаны сойтись: это одна и та же точка кадра.
    #[test]
    fn a_mask_point_is_the_same_on_the_picture_and_on_the_canvas() {
        let style = VisualStyle {
            scale_x: 0.5,
            scale_y: 2.0,
            offset_x: 100.0,
            offset_y: -50.0,
            rotation_degrees: 30.0,
            // И слой, уложенный в перспективе.
            laid: tilted(),
            ..VisualStyle::default()
        };
        let source = (1080.0, 1920.0);
        let on_picture = MaskSpace::on_picture(Extent::fitted(source, PROJECT), &style);
        let on_canvas = MaskSpace::on_canvas(&style, PROJECT);
        let apply = |map: Projection, point: (f64, f64)| {
            let [x, y] = map.apply([point.0, point.1]).unwrap();
            (x, y)
        };
        let near = |a: (f64, f64), b: (f64, f64)| (a.0 - b.0).hypot(a.1 - b.1) < 1e-6;
        for uv in [(0.0, 0.0), (1.0, 0.25), (0.3, 0.9)] {
            let frame = apply(on_picture.frame, uv);
            let on_screen = (frame.0 / 1920.0 + 0.5, frame.1 / 1080.0 + 0.5);
            assert!(near(apply(on_canvas.frame, on_screen), frame));
            assert!(near(
                apply(on_canvas.clip, on_screen),
                apply(on_picture.clip, uv)
            ));
        }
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
