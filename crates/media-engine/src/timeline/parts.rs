//! Что составной клип меняет у своих деталей, не трогая их самих: красит заново и рисует по частям.
//!
//! Содержимое у копий составного клипа общее, а цвета и прорисовка у каждой свои. Поэтому они
//! приходят снаружи и ложатся на детали, пока рисуется вложенный монтаж.
use super::{
    LineInk, LineSide, Moment, Rgba, ShapeInk, ShapeLine, ShapeLook, TextContent, TextLook,
    TextLooks, TextSpoken,
};
use property::{Gradient, GradientStop};
use std::{borrow::Cow, collections::BTreeMap};

/// Замена одного цвета. Непрозрачность у деталей своя: новая на неё умножается.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Repaint {
    pub from: [u8; 3],
    /// Цвет, каким его видно на экране, с непрозрачностью.
    pub to: [f32; 4],
}

/// Насколько нарисована деталь.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sketch {
    /// Доля линии, от нуля до единицы.
    pub line: f64,
    /// Насколько проступила заливка, от нуля до единицы.
    pub fill: f64,
    /// Толщина линии там, где своей обводки нет. `None` — такая линия не нужна.
    pub pen: Option<f64>,
    /// Какая доля всей прорисовки прошла. Столько нарисовано у линии без заливки: ждать ей некого.
    pub passed: f64,
}

impl Sketch {
    pub const WHOLE: Self = Self {
        line: 1.0,
        fill: 1.0,
        pen: None,
        passed: 1.0,
    };

    fn with(self, other: Self) -> Self {
        Self {
            line: self.line * other.line,
            fill: self.fill * other.fill,
            pen: self.pen.or(other.pen),
            passed: self.passed * other.passed,
        }
    }
}

/// Вид деталей в один момент.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartsLook {
    /// Применяются по порядку: сначала то, что просил сам клип, потом те, в ком он лежит.
    pub repaints: Vec<Repaint>,
    /// Прорисовка всего содержимого разом. `None` — нарисовано всё.
    pub whole: Option<Sketch>,
    /// Прорисовка отдельных клипов содержимого по их номерам.
    pub sketches: BTreeMap<u64, Sketch>,
}

/// Отвечает, что клип меняет у своих деталей в момент монтажа, на котором он лежит.
pub trait PartsSource: Send + Sync + std::fmt::Debug {
    fn parts_at(&self, at: Moment<'_>) -> PartsLook;
}

impl PartsLook {
    /// Насколько нарисован клип `id`.
    pub(crate) fn sketch_of(&self, id: u64) -> Sketch {
        let own = self.sketches.get(&id).copied().unwrap_or(Sketch::WHOLE);
        own.with(self.whole.unwrap_or(Sketch::WHOLE))
    }

    /// То, что достаётся содержимому клипа `id`, у которого есть и свои пожелания `inner`.
    pub(crate) fn passed_to(&self, id: u64, inner: Self) -> Self {
        let sketch = self
            .sketch_of(id)
            .with(inner.whole.unwrap_or(Sketch::WHOLE));
        let mut repaints = inner.repaints;
        repaints.extend(&self.repaints);
        Self {
            repaints,
            whole: (sketch != Sketch::WHOLE).then_some(sketch),
            sketches: inner.sketches,
        }
    }

    pub(crate) fn shape<'a>(&self, id: u64, look: Cow<'a, ShapeLook>) -> Cow<'a, ShapeLook> {
        let sketch = self.sketch_of(id);
        if self.repaints.is_empty() && sketch == Sketch::WHOLE {
            return look;
        }
        let mut look = look.into_owned();
        self.paint_shape(&mut look);
        Cow::Owned(look.sketched(sketch, [1.0; 2]))
    }

    fn paint_shape(&self, look: &mut ShapeLook) {
        match &mut look.fill {
            Some(ShapeInk::Flat(color)) => *color = self.painted(*color),
            Some(ShapeInk::Gradient { colors, .. }) => *colors = self.painted_gradient(colors),
            None => {}
        }
        match &mut look.line {
            Some((_, LineInk::Flat(color))) => *color = self.painted(*color),
            Some((_, LineInk::Along(colors))) => *colors = self.painted_gradient(colors),
            None => {}
        }
    }

    /// Титр, каким он виден в момент `at`.
    pub(crate) fn text<'a>(
        &self,
        content: &'a TextContent,
        at: Moment<'_>,
    ) -> Cow<'a, TextContent> {
        if self.repaints.is_empty() {
            return Cow::Borrowed(content);
        }
        let mut painted = content.clone();
        let mut look = *content.look.at(at);
        self.paint_text(&mut look);
        painted.look = TextLooks::Constant(look);
        for color in painted
            .parts
            .iter_mut()
            .filter_map(|part| part.color.as_mut())
        {
            *color = self.painted_solid(*color);
        }
        Cow::Owned(painted)
    }

    fn paint_text(&self, look: &mut TextLook) {
        let mut colors = vec![&mut look.fill.color];
        colors.extend(look.fill.gradient.as_mut().map(|gradient| &mut gradient.to));
        colors.extend(look.outline.as_mut().map(|outline| &mut outline.color));
        colors.extend(look.glow.as_mut().map(|glow| &mut glow.color));
        colors.extend(look.shadow.as_mut().map(|shadow| &mut shadow.color));
        colors.extend(look.plate.as_mut().map(|plate| &mut plate.color));
        colors.extend(look.spoken.as_mut().map(|spoken| match spoken {
            TextSpoken::Letters(color) | TextSpoken::Said(color) => color,
            TextSpoken::Plate(plate) => &mut plate.color,
        }));
        for color in colors {
            *color = self.painted_solid(*color);
        }
    }

    fn painted(&self, color: [f32; 4]) -> [f32; 4] {
        self.repaints.iter().fold(color, |color, repaint| {
            let [red, green, blue, alpha] = color;
            if [red, green, blue].map(to_byte) != repaint.from {
                return color;
            }
            let [red, green, blue, share] = repaint.to;
            [red, green, blue, alpha * share]
        })
    }

    fn painted_solid(&self, color: Rgba) -> Rgba {
        let parts = [color.red, color.green, color.blue, color.alpha];
        let [red, green, blue, alpha] = self
            .painted(parts.map(|part| f32::from(part) / 255.0))
            .map(to_byte);
        Rgba {
            red,
            green,
            blue,
            alpha,
        }
    }

    fn painted_gradient(&self, colors: &Gradient) -> Gradient {
        let stops = colors.stops().iter().map(|stop| GradientStop {
            at: stop.at,
            color: self.painted(stop.color),
        });
        // Места цветов прежние, а годятся они уже такими.
        Gradient::new(stops.collect()).unwrap_or_else(|| colors.clone())
    }
}

fn to_byte(part: f32) -> u8 {
    (part.clamp(0.0, 1.0) * 255.0).round() as u8
}

impl ShapeLook {
    /// Та же фигура, нарисованная не до конца. `stretch` — во сколько раз фигуру потом растянут:
    /// вспомогательная линия от этого не толстеет.
    #[must_use]
    pub fn sketched(mut self, sketch: Sketch, stretch: [f64; 2]) -> Self {
        let line_share = if self.fill.is_some() {
            sketch.line
        } else {
            sketch.passed
        };
        let line_share = line_share.clamp(0.0, 1.0);
        match (&mut self.line, sketch.pen, &self.fill) {
            (Some((line, _)), _, _) => {
                let [from, to] = line.drawn;
                line.drawn = [from, from + (to - from) * line_share];
            }
            // Своей обводки нет: рисуется край заливки, её же цветом. Линия лежит внутри, поэтому под
            // готовой заливкой пропадает незаметно.
            (None, Some(width), Some(fill)) => {
                let line = ShapeLine {
                    width,
                    side: LineSide::Inside,
                    stretch,
                    drawn: [0.0, line_share],
                    ..ShapeLine::default()
                };
                let ink = match fill {
                    ShapeInk::Flat(color) => LineInk::Flat(*color),
                    ShapeInk::Gradient { colors, .. } => LineInk::Along(colors.clone()),
                };
                self.line = Some((line, ink));
            }
            (None, _, _) => {}
        }
        let presence = sketch.fill.clamp(0.0, 1.0) as f32;
        if presence <= 0.0 {
            self.fill = None;
        }
        match &mut self.fill {
            Some(ShapeInk::Flat([.., alpha])) => *alpha *= presence,
            Some(ShapeInk::Gradient { colors, .. }) if presence < 1.0 => {
                *colors = faded(colors, presence);
            }
            _ => {}
        }
        self
    }
}

/// Те же цвета, но видимые лишь на долю `presence`.
pub fn faded(colors: &Gradient, presence: f32) -> Gradient {
    let stops = colors.stops().iter().map(|stop| {
        let [red, green, blue, alpha] = stop.color;
        GradientStop {
            at: stop.at,
            color: [red, green, blue, alpha * presence],
        }
    });
    // Места цветов прежние, а годятся они уже такими.
    Gradient::new(stops.collect()).unwrap_or_else(|| colors.clone())
}
