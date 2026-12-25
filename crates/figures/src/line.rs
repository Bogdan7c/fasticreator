//! Обводка: область вдоль контура.
use kurbo::{Affine, BezPath, Cap, Join as Corner, Stroke, StrokeOpts, stroke};

/// По какую сторону от края идёт обводка.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Side {
    Inside,
    #[default]
    Middle,
    Outside,
}

/// Чем обводка поворачивает на углу.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Join {
    #[default]
    Sharp,
    Round,
    Cut,
}

/// Острый луч звезды дал бы обводке иглу во весь кадр: длиннее стольких толщин угол срезается.
const LONGEST_SPIKE: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Line {
    pub width: f64,
    pub side: Side,
    pub join: Join,
    /// Во сколько раз фигуру потом растянут по каждой стороне. Обводка от этого не толстеет: она
    /// считается уже на растянутой фигуре.
    pub stretch: [f64; 2],
}

impl Line {
    /// Область обводки вокруг контура, пока без отрезанной стороны.
    pub(crate) fn around(&self, path: &BezPath, tolerance: f64) -> BezPath {
        let [across, down] = self.stretch;
        let stretch = Affine::scale_non_uniform(across, down);
        // Половина обводки ляжет не с той стороны края и пропадёт, поэтому она вдвое шире.
        let width = match self.side {
            Side::Middle => self.width,
            Side::Inside | Side::Outside => self.width * 2.0,
        };
        let style = Stroke::new(width)
            .with_caps(Cap::Butt)
            .with_miter_limit(LONGEST_SPIKE)
            .with_join(match self.join {
                Join::Sharp => Corner::Miter,
                Join::Round => Corner::Round,
                Join::Cut => Corner::Bevel,
            });
        let tolerance = tolerance * across.min(down);
        let outline = stroke(stretch * path, &style, &StrokeOpts::default(), tolerance);
        stretch.inverse() * outline
    }

    /// Есть ли что рисовать. Сложенную в линию фигуру обвести нельзя.
    pub(crate) fn is_visible(&self) -> bool {
        let numbers = [self.width, self.stretch[0], self.stretch[1]];
        numbers
            .iter()
            .all(|number| *number > 0.0 && number.is_finite())
    }
}

/// Насколько обводка выходит за край фигуры, если углы не острее, чем бывают у луча.
pub fn reach(line: &Line) -> f64 {
    let beyond = match line.side {
        Side::Inside => 0.0,
        Side::Middle => line.width / 2.0,
        Side::Outside => line.width,
    };
    let corner = match line.join {
        Join::Sharp => LONGEST_SPIKE,
        Join::Round | Join::Cut => 1.0,
    };
    beyond.max(0.0) * corner
}
