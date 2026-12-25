//! Движение частей титра: куда сдвинута, как повёрнута и насколько видна каждая буква.
use crate::timeline::{TextCount, TextPose, TextUnit, UnitPoses};
use lettering::{PlacedGlyph, Rect, Typeset};

pub(super) fn count(set: &Typeset) -> TextCount {
    TextCount {
        letters: set.letter_count,
        words: set.word_count,
        lines: set.lines.len(),
        scale: f64::from(set.scale()),
    }
}

/// Перевод места в тексте: `[x', y'] = rows * [x, y, 1]`.
pub(super) type Rows = [[f32; 3]; 2];

const STILL: Rows = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];

/// Сначала `first`, потом `second`.
pub(super) fn combined(first: &Rows, second: &Rows) -> Rows {
    second.map(|row| {
        let at = |column: usize| row[0] * first[0][column] + row[1] * first[1][column];
        [at(0), at(1), at(2) + row[2]]
    })
}

/// Состояние одной фигуры после всех движений.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Moved {
    pub(super) rows: Rows,
    pub(super) scale: f32,
    /// Ширина мягкого края в единицах проекта.
    pub(super) blur: f32,
    pub(super) opacity: f32,
}

impl Moved {
    pub(super) const REST: Self = Self {
        rows: STILL,
        scale: 1.0,
        blur: 0.0,
        opacity: 1.0,
    };

    /// Добавляет позу части, середина которой стоит в `center`.
    fn posed(self, pose: &TextPose, center: [f32; 2]) -> Self {
        let scale = pose.scale.max(0.0) as f32;
        let (sin, cos) = (pose.rotation_degrees.to_radians() as f32).sin_cos();
        let [x, y] = center;
        let turned = [[cos * scale, -sin * scale], [sin * scale, cos * scale]];
        let offset = pose.offset.map(|side| side as f32);
        let rows = [
            [
                turned[0][0],
                turned[0][1],
                x + offset[0] - turned[0][0] * x - turned[0][1] * y,
            ],
            [
                turned[1][0],
                turned[1][1],
                y + offset[1] - turned[1][0] * x - turned[1][1] * y,
            ],
        ];
        Self {
            rows: combined(&self.rows, &rows),
            scale: self.scale * scale,
            blur: self.blur + pose.blur.max(0.0) as f32,
            opacity: self.opacity * pose.opacity.clamp(0.0, 1.0) as f32,
        }
    }
}

/// Буква вращается вокруг середины своего роста, а не вокруг строки.
const LETTER_MIDDLE: f32 = 0.35;

fn center(place: &Rect) -> [f32; 2] {
    [
        (place.left + place.right) / 2.0,
        (place.top + place.bottom) / 2.0,
    ]
}

/// Где лежит часть текста, под которой нужна подложка.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Spot {
    pub(super) place: Rect,
    /// Самая мелкая часть, которой это место принадлежит целиком.
    pub(super) unit: TextUnit,
    pub(super) word: usize,
    pub(super) line: usize,
}

/// Позы всех букв и подложек в один момент.
pub(super) struct Motion<'a> {
    set: &'a Typeset,
    moves: &'a [UnitPoses],
    whole: Rect,
    /// Место каждого слова целиком, даже если оно разрезано переносом.
    words: Vec<Rect>,
}

impl<'a> Motion<'a> {
    pub(super) fn new(set: &'a Typeset, moves: &'a [UnitPoses], whole: Rect) -> Self {
        let mut words: Vec<Option<Rect>> = Vec::new();
        if moves.iter().any(|part| part.unit == TextUnit::Word) {
            words = vec![None; set.word_count];
            for glyph in &set.glyphs {
                let line = &set.lines[glyph.line].bounds;
                let own = Rect {
                    left: glyph.left,
                    top: line.top,
                    right: glyph.right,
                    bottom: line.bottom,
                };
                if let Some(place) = words.get_mut(glyph.word) {
                    *place = Some(place.map_or(own, |known| united(&known, &own)));
                }
            }
        }
        Self {
            set,
            moves,
            whole,
            words: words.into_iter().map(Option::unwrap_or_default).collect(),
        }
    }

    pub(super) fn letter(&self, glyph: &PlacedGlyph) -> Moved {
        self.moves.iter().fold(Moved::REST, |moved, part| {
            let (index, center) = match part.unit {
                TextUnit::Letter => (
                    glyph.letter,
                    [
                        (glyph.left + glyph.right) / 2.0,
                        glyph.baseline - glyph.size * LETTER_MIDDLE,
                    ],
                ),
                unit => self.larger_unit(unit, glyph.word, glyph.line),
            };
            let pose = part.poses.get(index);
            pose.map_or(moved, |pose| moved.posed(pose, center))
        })
    }

    /// Подложка едет вместе с частями не мельче себя. Буквы внутри неё движутся сами, а она
    /// появляется с первой из них и исчезает с последней.
    pub(super) fn plate(&self, spot: &Spot) -> Moved {
        self.moves.iter().fold(Moved::REST, |moved, part| {
            if part.unit >= spot.unit {
                let (index, center) = self.larger_unit(part.unit, spot.word, spot.line);
                let pose = part.poses.get(index);
                return pose.map_or(moved, |pose| moved.posed(pose, center));
            }
            let inside = self.set.glyphs.iter().filter(|glyph| match spot.unit {
                TextUnit::Letter | TextUnit::Word => {
                    glyph.word == spot.word && glyph.line == spot.line
                }
                TextUnit::Line => glyph.line == spot.line,
                TextUnit::Whole => true,
            });
            let brightest = inside
                .filter_map(|glyph| {
                    let index = match part.unit {
                        TextUnit::Letter => glyph.letter,
                        TextUnit::Word => glyph.word,
                        TextUnit::Line => glyph.line,
                        TextUnit::Whole => 0,
                    };
                    part.poses.get(index)
                })
                .map(|pose| pose.opacity)
                .fold(0.0, f64::max);
            Moved {
                opacity: moved.opacity * brightest.clamp(0.0, 1.0) as f32,
                ..moved
            }
        })
    }

    fn larger_unit(&self, unit: TextUnit, word: usize, line: usize) -> (usize, [f32; 2]) {
        match unit {
            TextUnit::Letter | TextUnit::Word => {
                let place = self.words.get(word).copied().unwrap_or(self.whole);
                (word, center(&place))
            }
            TextUnit::Line => (line, center(&self.set.lines[line].bounds)),
            TextUnit::Whole => (0, center(&self.whole)),
        }
    }
}

fn united(a: &Rect, b: &Rect) -> Rect {
    Rect {
        left: a.left.min(b.left),
        top: a.top.min(b.top),
        right: a.right.max(b.right),
        bottom: a.bottom.max(b.bottom),
    }
}
