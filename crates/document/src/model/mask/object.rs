//! Предмет, который показал человек: по этому его вырезают во всём клипе.
use crate::model::inherit::inherits;
use crate::model::time::{Time, TimeRange};
use crate::model::weight::{SharedPart, Weight, weighs};
use std::{fmt, sync::Arc};

/// Чем точка приходится предмету.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClueSide {
    Object,
    /// Лишнее: этого в маске быть не должно.
    Extra,
}

essence::essence! {
    enum ClueSide { Object, Extra }
}

/// Точка в долях сторон кадра файла.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ObjectClue {
    pub at: [f32; 2],
    pub side: ClueSide,
}

essence::essence! {
    struct ObjectClue { at, side }
}

/// Каким сделать край.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ObjectEdge {
    /// Чёткий: предметы, техника, силуэты.
    Hard,
    #[default]
    Soft,
    /// Волосы, шерсть, ветки: широкая полоса и просветы внутри.
    Hair,
}

essence::essence! {
    enum ObjectEdge { Hard, Soft, Hair }
}

impl ObjectEdge {
    pub const ALL: [Self; 3] = [Self::Hard, Self::Soft, Self::Hair];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Hard => "Hard",
            Self::Soft => "Soft",
            Self::Hair => "Hair",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct MaskObject {
    /// Кадр файла, на котором показали предмет: время исходника, а не клипа. Поэтому разрез и новая скорость его не
    /// портят.
    pub shown_at: Time,
    /// Рамка вокруг предмета: левый, верхний, правый и нижний край в долях кадра.
    pub frame: Option<[f32; 4]>,
    pub clues: Vec<ObjectClue>,
    /// Какое из прочтений сети выбрал человек: вещь целиком или её часть. `None` — решает сеть.
    pub reading: Option<u8>,
    pub edge: ObjectEdge,
    /// Кадры, поправленные руками, по порядку времени файла. Каждая правка действует до соседней.
    pub fixes: Vec<ObjectFix>,
}

essence::essence! {
    struct MaskObject { shown_at, frame, clues, reading, edge, fixes }
}

inherits!(MaskObject { shown_at, frame, clues, reading, edge, fixes; });

/// Что делает мазок.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixAction {
    Add,
    Remove,
    /// Здесь тонкие волосы: сеть посмотрит внимательнее.
    Hair,
}

essence::essence! {
    enum FixAction { Add, Remove, Hair }
}

/// Чем проведена правка. Длины — в долях высоты кадра файла.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FixFigure {
    /// Кисть; `reach` — половина её ширины.
    Brush { reach: f32 },
    /// Место между прежним краем и тем, куда его утянули. `snap` — как далеко край вправе уйти от линии к
    /// настоящему краю предмета; ноль — встать ровно на неё.
    Pulled { snap: f32 },
}

essence::essence! {
    enum FixFigure { Brush { reach }, Pulled { snap } }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FixStroke {
    pub action: FixAction,
    pub figure: FixFigure,
    /// В долях сторон кадра файла.
    pub points: Vec<[f32; 2]>,
}

essence::essence! {
    struct FixStroke { action, figure, points }
}

/// Форма предмета, какой человек увидел её перед правкой. Копия дешёвая.
#[derive(Clone, PartialEq, Eq)]
pub struct SeenCells(Arc<(u32, Vec<u8>)>);

impl SeenCells {
    /// `None` — клеток не столько, сколько нужно квадрату с такой стороной.
    pub fn new(side: u32, shares: Vec<u8>) -> Option<Self> {
        let is_whole = side > 0 && shares.len() as u64 == u64::from(side) * u64::from(side);
        is_whole.then(|| Self(Arc::new((side, shares))))
    }

    pub fn side(&self) -> u32 {
        self.0.0
    }

    /// Доли клеток строка за строкой: 128 и больше — предмет.
    pub fn shares(&self) -> &[u8] {
        &self.0.1
    }
}

impl fmt::Debug for SeenCells {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "SeenCells({})", self.side())
    }
}

/// Здесь названы сами клетки: по ним поправленный край кладут на соседние кадры.
impl essence::Essence for SeenCells {
    fn tell(&self, words: &mut essence::Words<'_>) {
        words.plain(self.side());
        words.bytes(self.shares().iter().copied());
    }
}

/// Кадр, поправленный руками.
#[derive(Debug, Clone, PartialEq)]
pub struct ObjectFix {
    /// Время исходника, как и у [`MaskObject::shown_at`].
    pub at: Time,
    pub shape: SeenCells,
    /// Мазки по порядку: следующий ложится поверх прежних.
    pub strokes: Vec<FixStroke>,
}

essence::essence! {
    struct ObjectFix { at, shape, strokes }
}

impl MaskObject {
    /// Показан ли здесь тот же предмет на том же кадре. Край и правки кадров не в счёт.
    pub fn is_shown_as(&self, other: &Self) -> bool {
        (self.shown_at, self.frame, self.reading) == (other.shown_at, other.frame, other.reading)
            && self.clues == other.clues
    }

    /// Правка этого кадра. `seen` — когда он виден: моменты внутри него — один и тот же кадр.
    pub fn fix_within(&self, seen: TimeRange) -> Option<usize> {
        self.fixes.iter().position(|fix| seen.contains(fix.at))
    }

    /// Кладёт мазок на кадр, который виден `seen`. `shape` — какой была форма, если этот кадр ещё не правили.
    pub fn add_stroke(&mut self, seen: TimeRange, shape: SeenCells, stroke: FixStroke) {
        if let Some(known) = self.fix_within(seen) {
            self.fixes[known].strokes.push(stroke);
            return;
        }
        // На кадре, где предмет показали, правка заменяет сам показ, поэтому и стоит в том же моменте.
        let is_shown_here = seen.contains(self.shown_at);
        let fix = ObjectFix {
            at: if is_shown_here {
                self.shown_at
            } else {
                seen.start()
            },
            shape,
            strokes: vec![stroke],
        };
        let place = self.fixes.partition_point(|known| known.at < fix.at);
        self.fixes.insert(place, fix);
    }

    /// Поправлен ли руками сам кадр, где предмет показали.
    pub fn is_shown_frame_fixed(&self) -> bool {
        self.fixes.iter().any(|fix| fix.at == self.shown_at)
    }

    /// Правки в порядке времени и с настоящими числами.
    fn has_sound_fixes(&self) -> bool {
        let is_finite = |stroke: &FixStroke| {
            let (FixFigure::Brush { reach: length } | FixFigure::Pulled { snap: length }) =
                stroke.figure;
            let points = stroke.points.iter().flatten();
            !stroke.points.is_empty()
                && length.is_finite()
                && length >= 0.0
                && points.into_iter().all(|side| side.is_finite())
        };
        self.fixes.windows(2).all(|pair| pair[0].at < pair[1].at)
            && self
                .fixes
                .iter()
                .all(|fix| fix.strokes.iter().all(is_finite))
    }

    /// Назван ли предмет: одними лишними точками его не назвать.
    pub fn is_named(&self) -> bool {
        let is_object = |clue: &ObjectClue| clue.side == ClueSide::Object;
        let sides = self.frame.iter().flatten();
        let points = self.clues.iter().flat_map(|clue| &clue.at);
        (self.frame.is_some() || self.clues.iter().any(is_object))
            && self.has_sound_fixes()
            && sides.chain(points).all(|side| side.is_finite())
    }
}

weighs!(MaskObject {
    heap: [fixes],
    lists: [clues],
    plain: [shown_at, frame, reading, edge],
    shared: [],
});
impl Weight for SeenCells {
    fn heap(&self) -> usize {
        0
    }

    fn note_shared(&self, found: &mut Vec<SharedPart>) {
        found.push(SharedPart::new(&*self.0, self.shares().len()));
    }
}
weighs!(ObjectFix {
    heap: [strokes, shape],
    lists: [],
    plain: [at],
    shared: [],
});
weighs!(FixStroke {
    heap: [],
    lists: [points],
    plain: [action, figure],
    shared: [],
});

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    /// Кадр длиной в сто тиков, который начинается здесь.
    fn frame(start: i64) -> TimeRange {
        TimeRange::new(Time::from_ticks(start), Time::from_ticks(start + 100)).unwrap()
    }

    fn stroke(x: f32) -> FixStroke {
        FixStroke {
            action: FixAction::Add,
            figure: FixFigure::Brush { reach: 0.05 },
            points: vec![[x, 0.5]],
        }
    }

    fn object() -> MaskObject {
        MaskObject {
            shown_at: Time::from_ticks(1_050),
            frame: Some([0.0, 0.0, 1.0, 1.0]),
            clues: Vec::new(),
            reading: None,
            edge: ObjectEdge::Soft,
            fixes: Vec::new(),
        }
    }

    #[test]
    fn strokes_of_one_frame_are_one_fix_and_fixes_stay_in_order() {
        let shape = SeenCells::new(2, vec![0; 4]).unwrap();
        let mut object = object();
        for (start, x) in [(2_000, 0.1), (500, 0.2), (2_000, 0.3), (1_000, 0.4)] {
            object.add_stroke(frame(start), shape.clone(), stroke(x));
        }
        let known: Vec<_> = object
            .fixes
            .iter()
            .map(|fix| (fix.at.ticks(), fix.strokes.len()))
            .collect();
        // На кадре, где предмет показали, правка стоит в том же моменте и заменяет показ.
        assert_eq!(known, [(500, 1), (1_050, 1), (2_000, 2)]);
        assert!(object.is_named() && object.is_shown_frame_fixed());
        object.fixes[0].strokes[0].points[0][0] = f32::NAN;
        assert!(!object.is_named());
        assert_eq!(SeenCells::new(2, vec![0; 5]), None);
    }
}
