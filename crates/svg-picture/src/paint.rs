//! Цвета и градиенты файла.
use crate::picture::{Color, Course, Paint, Skipped, Stop};
use std::collections::BTreeSet;
use usvg::tiny_skia_path::{Point, Transform};

/// `None` — такой краски у нас нет, деталь остаётся без неё.
pub(crate) fn paint_of(
    paint: &usvg::Paint,
    opacity: f32,
    onto: Transform,
    skipped: &mut BTreeSet<Skipped>,
) -> Option<Paint> {
    match paint {
        usvg::Paint::Color(color) => Some(Paint::Color(color_of(*color, opacity))),
        usvg::Paint::LinearGradient(gradient) => {
            let place = placed(onto.pre_concat(gradient.transform()));
            Some(Paint::Gradient {
                stops: stops_of(gradient.stops(), opacity),
                course: Course::Line {
                    from: place(gradient.x1(), gradient.y1()),
                    to: place(gradient.x2(), gradient.y2()),
                },
            })
        }
        usvg::Paint::RadialGradient(gradient) => {
            let onto = onto.pre_concat(gradient.transform());
            Some(Paint::Gradient {
                stops: stops_of(gradient.stops(), opacity),
                course: Course::Circle {
                    center: placed(onto)(gradient.cx(), gradient.cy()),
                    radius: f64::from(gradient.r().get()) * growth(onto),
                },
            })
        }
        usvg::Paint::Pattern(_) => {
            skipped.insert(Skipped::Patterns);
            None
        }
    }
}

/// Во сколько раз перевод увеличивает длины. У неравного по осям — в среднем.
pub(crate) fn growth(onto: Transform) -> f64 {
    let area = f64::from(onto.sx) * f64::from(onto.sy) - f64::from(onto.kx) * f64::from(onto.ky);
    area.abs().sqrt()
}

fn placed(onto: Transform) -> impl Fn(f32, f32) -> [f64; 2] {
    move |x, y| {
        let mut point = Point::from_xy(x, y);
        onto.map_point(&mut point);
        [f64::from(point.x), f64::from(point.y)]
    }
}

fn stops_of(stops: &[usvg::Stop], opacity: f32) -> Vec<Stop> {
    let stops = stops.iter().map(|stop| Stop {
        at: stop.offset().get(),
        color: color_of(stop.color(), stop.opacity().get() * opacity),
    });
    stops.collect()
}

fn color_of(color: usvg::Color, opacity: f32) -> Color {
    let part = |value: u8| f32::from(value) / 255.0;
    [
        part(color.red),
        part(color.green),
        part(color.blue),
        opacity,
    ]
}
