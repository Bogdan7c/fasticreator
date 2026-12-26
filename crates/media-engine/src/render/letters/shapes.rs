//! Слои титра: подложка, тень, свечение, обводка и сами буквы — списками четырёхугольников.
use super::{
    motion::{Motion, Moved, Rows, Spot, combined},
    sheet::Cell,
};
use crate::timeline::{
    PlateShape, Rgba, TextContent, TextLook, TextPlate, TextSpoken, TextUnit, UnitPoses,
};
use lettering::{PlacedGlyph, Rect, Typeset};

/// Поля те же, что у `Shape` в `letters.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(super) struct Shape {
    row_x: [f32; 4],
    row_y: [f32; 4],
    area: [f32; 4],
    source: [f32; 4],
    edge: [f32; 4],
    color: [f32; 4],
    second_color: [f32; 4],
    gradient: [f32; 4],
}

/// Вид фигуры: первые числа `letters.wgsl`.
const LETTER: f32 = 0.0;
const PLATE: f32 = 1.0;
const PICTURE: f32 = 2.0;

/// Один слой оформления.
pub(super) struct Layer {
    pub(super) label: &'static str,
    /// Фигуры, которые читают лист букв или обходятся без него.
    pub(super) shapes: Vec<Shape>,
    /// Цветные рисунки: номер в списке эмодзи и фигура.
    pub(super) pictures: Vec<(usize, Shape)>,
    /// Перекрытия букв не должны становиться плотнее.
    pub(super) united: bool,
    /// Радиус размытия готового слоя в пикселях холста.
    pub(super) blur: f32,
    /// На сколько весь слой сдвинут от букв, в единицах проекта: тень.
    pub(super) shift: [f32; 2],
}

/// Где в позе начинается каждая часть титра.
pub(super) struct Heads {
    pub(super) unit: TextUnit,
    pub(super) of_parts: Vec<Option<usize>>,
    /// Части едут целиком: собственное движение остаётся при них.
    pub(super) is_rigid: bool,
}

impl Heads {
    fn of_glyph(&self, glyph: &PlacedGlyph) -> Option<usize> {
        let part = match self.unit {
            TextUnit::Letter => glyph.letter,
            TextUnit::Word => glyph.word,
            TextUnit::Line => glyph.line,
            TextUnit::Whole => 0,
        };
        self.of_parts.get(part).copied().flatten()
    }

    /// Подложка едет, только если вся лежит под одной частью.
    fn of_spot(&self, spot: &Spot) -> Option<usize> {
        if self.unit < spot.unit {
            return None;
        }
        let part = match self.unit {
            TextUnit::Letter => return None,
            TextUnit::Word => spot.word,
            TextUnit::Line => spot.line,
            TextUnit::Whole => 0,
        };
        self.of_parts.get(part).copied().flatten()
    }
}

/// Начало позы, как его ждёт шейдер: счёт с единицы, ноль — позы нет.
fn told(head: Option<usize>) -> f32 {
    head.map_or(0.0, |head| (head + 1) as f32)
}

/// Доля свечения, которую занимает расширенная буква; остальное — размытие вокруг неё.
const GLOW_CORE: f32 = 0.25;

/// Где на холсте лежит набранный текст.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Ground {
    /// Левый верхний угол полосы набора, в единицах проекта.
    pub(super) origin: [f32; 2],
    pub(super) pixels_per_unit: f32,
}

/// Перевод места в тексте в пиксели холста.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Transform {
    rows: Rows,
    /// Пикселей холста в единице текста.
    scale: f32,
}

impl Transform {
    /// Сначала движение самой буквы, потом место текста на холсте.
    fn moved(&self, own: &Moved) -> Self {
        Self {
            rows: combined(&own.rows, &self.rows),
            scale: self.scale * own.scale,
        }
    }
}

impl Ground {
    /// Текст на своём месте, сдвинутый на `shift` единиц.
    fn still(&self, shift: [f32; 2]) -> Transform {
        let scale = self.pixels_per_unit;
        Transform {
            rows: [
                [scale, 0.0, (self.origin[0] + shift[0]) * scale],
                [0.0, scale, (self.origin[1] + shift[1]) * scale],
            ],
            scale,
        }
    }
}

/// Чем закрашена фигура.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Paint {
    from: [f32; 4],
    to: [f32; 4],
    gradient: [f32; 4],
}

impl Paint {
    fn flat(color: Rgba) -> Self {
        let color = straight(color);
        Self {
            from: color,
            to: color,
            gradient: [0.0; 4],
        }
    }

    /// Заливка букв: градиент тянется через весь текст.
    fn fill(look: &TextLook, bounds: &Rect) -> Self {
        let flat = Self::flat(look.fill.color);
        let Some(gradient) = look.fill.gradient else {
            return flat;
        };
        let (sin, cos) = (gradient.angle_degrees.to_radians() as f32).sin_cos();
        // Длина текста вдоль направления градиента: на краях ровно начальный и конечный цвета.
        let length = (bounds.width() * cos).abs() + (bounds.height() * sin).abs();
        let length = length.max(1e-3);
        let center = [
            (bounds.left + bounds.right) / 2.0,
            (bounds.top + bounds.bottom) / 2.0,
        ];
        let (x, y) = (cos / length, sin / length);
        Self {
            from: flat.from,
            to: straight(gradient.to),
            gradient: [x, y, 0.5 - center[0] * x - center[1] * y, 0.0],
        }
    }
}

fn straight(color: Rgba) -> [f32; 4] {
    [color.red, color.green, color.blue, color.alpha].map(|channel| f32::from(channel) / 255.0)
}

/// На сколько единиц проекта раздвигаются края букв. Размытие считается уже по готовому слою.
pub(super) fn reach(look: &TextLook) -> f32 {
    let outline = look.outline.map_or(0.0, |outline| outline.width);
    let glow = look.glow.map_or(0.0, |glow| glow.radius) as f32 * GLOW_CORE;
    outline.max(0.0) as f32 + glow.max(0.0)
}

/// Насколько оформление выходит за буквы: столько холста нужно вокруг текста.
pub(super) fn margin(look: &TextLook) -> f64 {
    let outline = look.outline.map_or(0.0, |outline| outline.width);
    let glow = look.glow.map_or(0.0, |glow| glow.radius);
    let shadow = look.shadow.map_or(0.0, |shadow| {
        let [x, y] = shadow.offset.map(f64::abs);
        x.max(y) + shadow.blur
    });
    let spoken = match look.spoken {
        Some(TextSpoken::Plate(plate)) => plate.padding,
        Some(TextSpoken::Letters(_) | TextSpoken::Said(_)) | None => 0.0,
    };
    let plate = look.plate.map_or(0.0, |plate| plate.padding);
    outline.max(0.0) + look.blur + glow.max(shadow) + plate.max(spoken)
}

/// Титр в один момент времени.
pub(super) struct Moment<'a> {
    pub(super) look: &'a TextLook,
    /// Номер слова, которое сейчас звучит и выделено.
    pub(super) spoken: Option<usize>,
    pub(super) poses: &'a [UnitPoses],
    /// Части, которые ведёт физика. `None` — титр стоит сам.
    pub(super) carried: Option<&'a Heads>,
    /// Середина кадра в отсчёте набора.
    pub(super) frame_middle: [f32; 2],
}

/// Слои снизу вверх.
pub(super) fn layers(
    content: &TextContent,
    moment: &Moment<'_>,
    set: &Typeset,
    ink: &Ink<'_>,
    ground: &Ground,
) -> Vec<Layer> {
    let Some(bounds) = set.bounds() else {
        return Vec::new();
    };
    let Moment {
        look,
        spoken,
        poses,
        carried,
        frame_middle,
    } = *moment;
    let motion = Motion::new(set, poses, bounds, frame_middle);
    let mut layers = Vec::new();
    if let Some(plate) = &look.plate {
        layers.push(Layer {
            label: "Text plate",
            shapes: plates(
                plate,
                &spots(plate.shape, set, &bounds),
                (&motion, carried),
                ground,
            ),
            pictures: Vec::new(),
            united: true,
            blur: 0.0,
            shift: [0.0; 2],
        });
    }
    let spoken = look.spoken.zip(spoken);
    if let Some((TextSpoken::Plate(plate), now)) = &spoken {
        let mut place = words(set);
        // Слово, разрезанное переносом, выделяется на обеих строках.
        place.retain(|spot| spot.word == *now);
        layers.push(Layer {
            label: "Spoken word plate",
            shapes: plates(plate, &place, (&motion, carried), ground),
            pictures: Vec::new(),
            united: true,
            blur: 0.0,
            shift: [0.0; 2],
        });
    }
    let letters = Letters {
        set,
        ink,
        motion: &motion,
        carried,
        ground,
    };
    let outline_width = look
        .outline
        .map_or(0.0, |outline| outline.width.max(0.0) as f32);
    let blur = look.blur.max(0.0) as f32;
    let common = Paint::fill(look, &bounds);
    let fill = |glyph: &PlacedGlyph| {
        let own = glyph
            .part
            .and_then(|part| content.parts.get(part))
            .and_then(|part| part.color);
        // Звучащее слово заметно, даже если у него уже есть свой цвет.
        let spoken = spoken.and_then(|(spoken, now)| spoken.letters(glyph.word, now));
        spoken.or(own).map_or(common, Paint::flat)
    };
    if let Some(shadow) = look.shadow {
        let stroke = Stroke {
            grow: outline_width,
            shift: shadow.offset.map(|side| side as f32),
            blur: shadow.blur.max(0.0) as f32 + blur,
        };
        let paint = Paint::flat(shadow.color);
        let pictures = Pictures::Silhouette;
        layers.push(letters.layer("Text shadow", &stroke, pictures, |_| Coat::of(paint)));
    }
    if let Some(glow) = look.glow {
        let radius = glow.radius.max(0.0) as f32;
        let stroke = Stroke {
            grow: outline_width + radius * GLOW_CORE,
            shift: [0.0; 2],
            blur: radius * (1.0 - GLOW_CORE) + blur,
        };
        let paint = Paint::flat(glow.color);
        let pictures = Pictures::Silhouette;
        layers.push(letters.layer("Text glow", &stroke, pictures, |_| Coat::of(paint)));
    }
    if let Some(outline) = look.outline.filter(|outline| outline.width > 0.0) {
        let stroke = Stroke {
            grow: outline_width,
            shift: [0.0; 2],
            blur,
        };
        let paint = Paint::flat(outline.color);
        layers.push(
            letters.layer("Text outline", &stroke, Pictures::Skip, |glyph| Coat {
                paint,
                around: Some(fill(glyph)),
            }),
        );
    }
    let stroke = Stroke {
        grow: 0.0,
        shift: [0.0; 2],
        blur,
    };
    layers.push(Layer {
        united: false,
        ..letters.layer("Text", &stroke, Pictures::Colored, |glyph| {
            Coat::of(fill(glyph))
        })
    });
    layers.retain(|layer| !(layer.shapes.is_empty() && layer.pictures.is_empty()));
    layers
}

/// Как рисовать край букв; размеры — в единицах проекта.
struct Stroke {
    grow: f32,
    shift: [f32; 2],
    blur: f32,
}

/// Чем покрыт один знак слоя.
struct Coat {
    paint: Paint,
    /// Заливка буквы, которую обводит слой: сквозь прозрачную обводка не просвечивает.
    around: Option<Paint>,
}

impl Coat {
    fn of(paint: Paint) -> Self {
        Self {
            paint,
            around: None,
        }
    }
}

/// Чем в слое становится цветной рисунок.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pictures {
    Colored,
    Silhouette,
    /// Края у рисунка нет, обводить нечего.
    Skip,
}

/// Из чего рисуются знаки.
pub(super) struct Ink<'a> {
    /// Место каждого знака набора на листе букв.
    pub(super) cells: &'a [Option<Cell>],
    /// Рисунок каждого знака набора: номер в списке эмодзи и его размеры.
    pub(super) pictures: &'a [Option<(usize, EmojiPlace)>],
}

/// Место рисунка относительно начала знака, в долях кегля.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct EmojiPlace {
    pub(super) left: f32,
    pub(super) top: f32,
    pub(super) size: [f32; 2],
    pub(super) pixels_per_em: f32,
}

struct Letters<'a> {
    set: &'a Typeset,
    ink: &'a Ink<'a>,
    motion: &'a Motion<'a>,
    carried: Option<&'a Heads>,
    ground: &'a Ground,
}

impl Letters<'_> {
    fn layer(
        &self,
        label: &'static str,
        stroke: &Stroke,
        pictures: Pictures,
        coat: impl Fn(&PlacedGlyph) -> Coat,
    ) -> Layer {
        let still = self.ground.still(stroke.shift);
        let mut layer = Layer {
            label,
            shapes: Vec::with_capacity(self.set.glyphs.len()),
            pictures: Vec::new(),
            united: true,
            blur: stroke.blur * self.ground.pixels_per_unit,
            shift: stroke.shift,
        };
        for (index, glyph) in self.set.glyphs.iter().enumerate() {
            let carried = self.carried;
            let head = carried.and_then(|carried| carried.of_glyph(glyph));
            let mut moved = self.motion.letter(glyph);
            if head.is_some() && carried.is_some_and(|carried| !carried.is_rigid) {
                // Место согнутой буквы целиком знает её сетка.
                (moved.rows, moved.scale) = (Moved::REST.rows, Moved::REST.scale);
            }
            let head = told(head);
            if moved.opacity <= 0.0 || moved.scale <= 0.0 {
                continue;
            }
            let transform = still.moved(&moved);
            let Coat { paint, around } = coat(glyph);
            if let Some(cell) = self.ink.cells[index] {
                let swell = self.set.faces[glyph.face].swell() * glyph.size;
                let mut shape = letter_shape(glyph, &cell, &transform);
                shape.edge = [
                    (stroke.grow + swell) * transform.scale,
                    moved.blur * transform.scale,
                    moved.opacity,
                    head,
                ];
                let mut shape = shape.painted(&paint);
                let fill = around.map_or([1.0; 2], |fill| {
                    // Сама обводка ровная, поэтому место градиента занимает градиент заливки.
                    shape.gradient = fill.gradient;
                    [fill.from, fill.to].map(|color| color[3] * moved.opacity)
                });
                [shape.source[3], shape.gradient[3]] = fill;
                layer.shapes.push(shape);
            } else if let Some((picture, place)) = self.ink.pictures[index]
                && pictures != Pictures::Skip
            {
                let silhouette = pictures == Pictures::Silhouette;
                let mut shape = picture_shape(glyph, &place, &transform, silhouette, moved.blur);
                // Рисунок прозрачнеет вместе с заливкой, но цвета сохраняет.
                let own = if silhouette { 1.0 } else { paint.from[3] };
                shape.edge = [0.0, moved.blur * transform.scale, own * moved.opacity, head];
                layer.pictures.push((picture, shape.painted(&paint)));
            }
        }
        layer
    }
}

impl Shape {
    fn painted(mut self, paint: &Paint) -> Self {
        self.color = paint.from;
        self.second_color = paint.to;
        self.gradient = paint.gradient;
        self
    }
}

fn letter_shape(glyph: &PlacedGlyph, cell: &Cell, transform: &Transform) -> Shape {
    // Точек листа в единице текста.
    let density = cell.pixels_per_em / glyph.size;
    // Крайняя точка ячейки нужна сглаживанию и сама не рисуется.
    let inset = 0.5;
    let left = glyph.x + (cell.offset[0] + inset) / density;
    let top = glyph.baseline + (cell.offset[1] + inset) / density;
    let [row_x, row_y] = transform.rows;
    Shape {
        row_x: [row_x[0], row_x[1], row_x[2], LETTER],
        row_y: [row_y[0], row_y[1], row_y[2], transform.scale / density],
        area: [
            left,
            top,
            left + (cell.width - 2.0 * inset) / density,
            top + (cell.height - 2.0 * inset) / density,
        ],
        source: [cell.left + inset, cell.top + inset, density, 1.0],
        ..Shape::default()
    }
}

fn picture_shape(
    glyph: &PlacedGlyph,
    place: &EmojiPlace,
    transform: &Transform,
    silhouette: bool,
    blur: f32,
) -> Shape {
    let density = place.pixels_per_em / glyph.size;
    // Мягкий край уходит за рисунок на половину своей ширины.
    let margin = blur / 2.0;
    let left = glyph.x + place.left * glyph.size - margin;
    let top = glyph.baseline + place.top * glyph.size - margin;
    let [row_x, row_y] = transform.rows;
    Shape {
        row_x: [row_x[0], row_x[1], row_x[2], PICTURE],
        row_y: [row_y[0], row_y[1], row_y[2], transform.scale / density],
        area: [
            left,
            top,
            left + place.size[0] / density + 2.0 * margin,
            top + place.size[1] / density + 2.0 * margin,
        ],
        source: [
            -margin * density,
            -margin * density,
            density,
            if silhouette { 1.0 } else { 0.0 },
        ],
        ..Shape::default()
    }
}

/// Запас вокруг подложки на сглаживание, в пикселях холста.
const PLATE_MARGIN: f32 = 2.0;

/// Куда ложатся подложки такой формы.
fn spots(shape: PlateShape, set: &Typeset, bounds: &Rect) -> Vec<Spot> {
    match shape {
        PlateShape::Block => vec![Spot {
            place: *bounds,
            unit: TextUnit::Whole,
            word: 0,
            line: 0,
        }],
        PlateShape::Line => {
            let lines = set.lines.iter().enumerate();
            let visible = lines.filter(|(_, line)| line.bounds.width() > 0.0);
            visible
                .map(|(index, line)| Spot {
                    place: line.bounds,
                    unit: TextUnit::Line,
                    word: 0,
                    line: index,
                })
                .collect()
        }
        PlateShape::Word => words(set),
    }
}

fn plates(
    plate: &TextPlate,
    spots: &[Spot],
    (motion, carried): (&Motion<'_>, Option<&Heads>),
    ground: &Ground,
) -> Vec<Shape> {
    let still = ground.still([0.0; 2]);
    let paint = Paint::flat(plate.color);
    let padding = plate.padding.max(0.0) as f32;
    // По бокам полей вдвое больше: сверху и снизу место уже есть внутри самой строки.
    let (side, above) = (padding, padding / 2.0);
    let mut shapes = Vec::with_capacity(spots.len());
    for spot in spots {
        let moved = motion.plate(spot);
        if moved.opacity <= 0.0 || moved.scale <= 0.0 {
            continue;
        }
        let transform = still.moved(&moved);
        // Вместе с размытием подложка расплывается наружу на половину мягкого края.
        let margin = PLATE_MARGIN / transform.scale + moved.blur / 2.0;
        let place = &spot.place;
        let half = (place.width() / 2.0 + side).min(place.height() / 2.0 + above);
        let [row_x, row_y] = transform.rows;
        let shape = Shape {
            row_x: [row_x[0], row_x[1], row_x[2], PLATE],
            row_y: [row_y[0], row_y[1], row_y[2], transform.scale],
            area: [
                place.left - side - margin,
                place.top - above - margin,
                place.right + side + margin,
                place.bottom + above + margin,
            ],
            source: [
                margin,
                half * plate.roundness.clamp(0.0, 1.0) as f32,
                0.0,
                0.0,
            ],
            edge: [
                0.0,
                moved.blur * transform.scale,
                moved.opacity,
                told(carried.and_then(|carried| carried.of_spot(spot))),
            ],
            ..Shape::default()
        };
        shapes.push(shape.painted(&paint));
    }
    shapes
}

/// Место каждого слова: слово, разрезанное переносом, даёт по подложке на строку.
fn words(set: &Typeset) -> Vec<Spot> {
    let mut words: Vec<Spot> = Vec::new();
    for glyph in &set.glyphs {
        let line = &set.lines[glyph.line].bounds;
        let known = words
            .iter_mut()
            .find(|spot| (spot.line, spot.word) == (glyph.line, glyph.word));
        match known {
            Some(spot) => {
                spot.place.left = spot.place.left.min(glyph.left);
                spot.place.right = spot.place.right.max(glyph.right);
            }
            None => words.push(Spot {
                place: Rect {
                    left: glyph.left,
                    top: line.top,
                    right: glyph.right,
                    bottom: line.bottom,
                },
                unit: TextUnit::Word,
                word: glyph.word,
                line: glyph.line,
            }),
        }
    }
    words
}
