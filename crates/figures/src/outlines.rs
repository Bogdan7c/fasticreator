//! Рисунок из готовых контуров: деталь логотипа или буквы, пришедшие из файла.
use crate::track::Track;
use kurbo::{Affine, BezPath, Shape as _};
use std::sync::Arc;

/// Что считать внутренностью там, где контуры лежат друг на друге.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rule {
    /// Дырка там, где контур обошли в обратную сторону.
    #[default]
    Winding,
    /// Дырка через раз.
    EvenOdd,
}

essence::essence! {
    enum Rule { Winding, EvenOdd }
}

/// Контуры, внутренность которых считают вместе: у буквы «о» их два.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub tracks: Vec<Track>,
    pub rule: Rule,
}

essence::essence! {
    struct Piece { tracks, rule }
}

/// Контуры вокруг нуля вместе со своим настоящим размером: под него их растягивают до нужного.
#[derive(Clone, Debug, PartialEq)]
pub struct Outlines {
    pieces: Arc<[Piece]>,
    size: [f64; 2],
}

essence::essence! {
    struct Outlines { pieces, size }
}

impl Outlines {
    /// Ставит середину контуров в ноль. Отдаёт их и место, где середина была. `None` — рисовать нечего
    /// или среди чисел есть не числа.
    pub fn centered(mut pieces: Vec<Piece>) -> Option<(Self, [f64; 2])> {
        let [low, high] = bounds_of(&pieces)?;
        let middle = [0, 1].map(|axis| (low[axis] + high[axis]) / 2.0);
        for track in pieces.iter_mut().flat_map(|piece| &mut piece.tracks) {
            let moved = track.knots.iter().map(|knot| {
                let mut knot = *knot;
                knot.at = [0, 1].map(|axis| knot.at[axis] - middle[axis]);
                knot
            });
            track.knots = moved.collect();
        }
        let own = Self {
            pieces: pieces.into(),
            size: [0, 1].map(|axis| high[axis] - low[axis]),
        };
        Some((own, middle))
    }

    /// Контуры, которые уже стоят серединой в нуле: такими их хранит проект.
    pub fn restored(pieces: Vec<Piece>) -> Option<Self> {
        let [low, high] = bounds_of(&pieces)?;
        Some(Self {
            pieces: pieces.into(),
            size: [0, 1].map(|axis| high[axis] - low[axis]),
        })
    }

    pub fn pieces(&self) -> &[Piece] {
        &self.pieces
    }

    /// Настоящий размер контуров. У прямой линии одна из сторон — ноль.
    pub const fn size(&self) -> [f64; 2] {
        self.size
    }

    /// Каждый кусок своим путём, растянутый до размера `size`.
    pub(crate) fn paths(&self, size: [f64; 2]) -> impl Iterator<Item = (BezPath, Rule)> {
        // Тянуть по стороне, которой нет, нечего.
        let ratio = [0, 1].map(|axis| match self.size[axis] {
            own if own > 0.0 => size[axis] / own,
            _ => 1.0,
        });
        let stretch = Affine::scale_non_uniform(ratio[0], ratio[1]);
        self.pieces.iter().map(move |piece| {
            let mut path = BezPath::new();
            for track in &piece.tracks {
                path.extend(track.path());
            }
            (stretch * path, piece.rule)
        })
    }
}

fn bounds_of(pieces: &[Piece]) -> Option<[[f64; 2]; 2]> {
    let mut path = BezPath::new();
    for track in pieces.iter().flat_map(|piece| &piece.tracks) {
        path.extend(track.path());
    }
    if path.is_empty() || !path.is_finite() {
        return None;
    }
    let bounds = path.bounding_box();
    Some([[bounds.x0, bounds.y0], [bounds.x1, bounds.y1]])
}
