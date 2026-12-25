//! Готовые списки отрезков для видеокарты. Расчёт контура идёт на процессоре и стоит половину
//! времени кадра, а неподвижной фигуре он нужен один раз.
use super::{Edge, FILL, LINE, Step};
use crate::timeline::{LineInk, PixelSize, ShapeFigure, ShapeLine, ShapeLook};
use figures::Canvas;
use std::rc::Rc;

/// Всё, от чего зависит контур. Цвета сюда не входят: перекрашенную фигуру заново не считают.
#[derive(Clone, PartialEq)]
struct Key {
    canvas: Canvas,
    raster: PixelSize,
    size: [f64; 2],
    line: Option<ShapeLine>,
    /// Закрашена ли середина.
    is_filled: bool,
    /// Меняется ли цвет вдоль линии.
    flows: bool,
    figure: ShapeFigure,
}

/// Список для прохода: размер картинки и за ним сами отрезки.
pub(super) struct Strokes {
    pub(super) parameters: Vec<u8>,
    pub(super) count: usize,
}

impl Strokes {
    fn new<T: bytemuck::Pod>(raster: PixelSize, list: &[T]) -> Self {
        let sizes = [raster.width as f32, raster.height as f32, 0.0, 0.0];
        let mut parameters = bytemuck::bytes_of(&sizes).to_vec();
        parameters.extend_from_slice(bytemuck::cast_slice(list));
        Self {
            parameters,
            count: list.len(),
        }
    }
}

pub(super) struct Outline {
    /// `None` — рисовать нечего.
    pub(super) edges: Option<Strokes>,
    /// Доля линии рядом с ней. Нужна, только когда цвет вдоль неё меняется.
    pub(super) course: Option<Strokes>,
}

struct Kept {
    key: Key,
    outline: Rc<Outline>,
    used_at: u64,
}

/// Контуры прошлого кадра. Что кадру не понадобилось, памяти больше не занимает.
#[derive(Default)]
pub(in crate::render) struct OutlineCache {
    kept: Vec<Kept>,
    frame: u64,
    /// Где искать следующий: фигуры от кадра к кадру идут в одном порядке, и нужный контур почти
    /// всегда стоит сразу за прошлым.
    next: usize,
    /// Сколько контуров посчитано за всё время.
    #[cfg(test)]
    pub(in crate::render) traced: usize,
}

impl OutlineCache {
    pub(in crate::render) const fn begin_frame(&mut self) {
        self.frame += 1;
        self.next = 0;
    }

    pub(in crate::render) fn finish_frame(&mut self) {
        let frame = self.frame;
        self.kept.retain(|kept| kept.used_at == frame);
    }

    pub(super) fn outline(
        &mut self,
        look: &ShapeLook,
        raster: PixelSize,
        canvas: Canvas,
    ) -> Rc<Outline> {
        let key = Key {
            canvas,
            raster,
            size: look.size,
            line: look.line.as_ref().map(|(line, _)| *line),
            is_filled: look.fill.is_some(),
            flows: matches!(look.line, Some((_, LineInk::Along(_)))),
            figure: look.figure.clone(),
        };
        let (before, after) = self.kept.split_at(self.next.min(self.kept.len()));
        let ahead = after.iter().position(|kept| kept.key == key);
        let ahead = ahead.map(|index| index + before.len());
        let found = ahead.or_else(|| before.iter().position(|kept| kept.key == key));
        let index = found.unwrap_or_else(|| {
            #[cfg(test)]
            {
                self.traced += 1;
            }
            let outline = Rc::new(traced(&key));
            self.kept.push(Kept {
                key,
                outline,
                used_at: self.frame,
            });
            self.kept.len() - 1
        });
        self.next = index + 1;
        let kept = &mut self.kept[index];
        kept.used_at = self.frame;
        Rc::clone(&kept.outline)
    }
}

fn traced(key: &Key) -> Outline {
    const NOTHING: Outline = Outline {
        edges: None,
        course: None,
    };
    let traced = figures::trace(&key.figure, key.size, key.line.as_ref(), key.canvas);
    let Some([_, _, right, _]) = traced.bounds() else {
        return NOTHING;
    };
    let edges = |list: &figures::Edges, kind| {
        let edge = |ends: &[f32; 4]| Edge {
            ends: *ends,
            reach: [right, kind, 0.0, 0.0],
        };
        list.0.iter().map(edge).collect::<Vec<_>>()
    };
    let mut list = Vec::new();
    if key.is_filled {
        list = edges(&traced.fill, FILL);
    }
    list.extend(edges(&traced.line, LINE));
    // Контур есть, а рисовать нечего: заливки нет, а линия ещё не началась.
    if list.is_empty() {
        return NOTHING;
    }
    let course = key.line.as_ref().filter(|_| key.flows).map(|line| {
        let steps = figures::steps(&key.figure, key.size, line, key.canvas);
        let steps = steps.iter().map(|step| Step {
            ends: [step.from[0], step.from[1], step.to[0], step.to[1]].map(|side| side as f32),
            course: [
                step.shares[0] as f32,
                step.shares[1] as f32,
                step.half_width as f32,
                0.0,
            ],
        });
        Strokes::new(key.raster, &steps.collect::<Vec<_>>())
    });
    Outline {
        edges: Some(Strokes::new(key.raster, &list)),
        course,
    }
}
