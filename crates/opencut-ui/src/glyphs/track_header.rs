//! Значки заголовков дорожек, измеренные по эталону 9.5.0.4050 (см. `docs/ui-parity-measurements.md`).
//!
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`); ошибка каждого
//! значка записана в `docs/icon-parity.md`. Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::timeline_icons::TimelineIconKind;

/// Дорожка видео: рамка кадра с маленьким треугольником.
pub const FILM: Glyph = Glyph {
    name: "film",
    width: 12.0,
    height: 10.0,
    stroke: 0.97,
    parts: &[
        Part::Outline(&[(0.58, 0.51), (11.42, 0.42), (11.28, 8.84), (0.65, 8.79)]),
        Part::Fill(&[(4.75, 2.83), (4.68, 6.67), (7.78, 4.70)]),
    ],
};

/// Замок: дужка и корпус.
pub const LOCK: Glyph = Glyph {
    name: "lock",
    width: 8.0,
    height: 9.0,
    stroke: 1.41,
    parts: &[
        Part::Outline(&[(0.93, 4.37), (7.07, 4.37), (7.00, 8.00), (1.00, 8.00)]),
        Part::Arc {
            center: (4.00, 2.68),
            radius: 1.88,
            from_deg: 179.4,
            to_deg: 361.0,
        },
        Part::Thick {
            width: 1.20,
            part: &Part::Line((2.38, 2.93), (1.50, 4.40)),
        },
        Part::Thick {
            width: 1.20,
            part: &Part::Line((7.00, 3.80), (6.50, 4.90)),
        },
    ],
};

/// Видимость: глаз с зрачком.
pub const EYE: Glyph = Glyph {
    name: "eye",
    width: 10.0,
    height: 7.0,
    stroke: 1.00,
    parts: &[
        Part::Outline(&[
            (0.30, 3.80),
            (2.45, 1.60),
            (5.00, 0.95),
            (7.55, 1.60),
            (9.70, 3.80),
            (7.92, 5.80),
            (5.03, 6.85),
            (2.08, 5.80),
        ]),
        Part::Ring {
            center: (4.97, 3.85),
            radius: 1.40,
        },
        Part::Disc {
            center: (4.91, 4.29),
            radius: 0.80,
        },
    ],
};

/// Звук дорожки: динамик с двумя волнами.
pub const VOLUME: Glyph = Glyph {
    name: "volume",
    width: 12.0,
    height: 8.0,
    stroke: 0.98,
    parts: &[
        Part::Path(&[(6.62, 0.99), (1.40, 2.77), (1.36, 4.85), (6.00, 6.76)]),
        Part::Line((5.50, 0.06), (5.91, 7.51)),
        Part::Arc {
            center: (6.60, 3.82),
            radius: 1.86,
            from_deg: -46.3,
            to_deg: 56.4,
        },
        Part::Arc {
            center: (5.95, 3.80),
            radius: 4.63,
            from_deg: -47.4,
            to_deg: 51.9,
        },
    ],
};

/// Ещё: три точки.
pub const MORE: Glyph = Glyph {
    name: "more",
    width: 9.0,
    height: 2.0,
    stroke: 1.18,
    parts: &[
        Part::Disc {
            center: (1.31, 1.24),
            radius: 1.03,
        },
        Part::Disc {
            center: (4.86, 1.19),
            radius: 1.06,
        },
        Part::Disc {
            center: (8.16, 1.17),
            radius: 1.07,
        },
    ],
};

/// Дорожка текста: буквы «TI» с засечками.
pub const TEXT_TRACK: Glyph = Glyph {
    name: "text_track",
    width: 16.0,
    height: 10.0,
    stroke: 1.25,
    parts: &[
        Part::Thick {
            width: 0.65,
            part: &Part::Line((0.68, 0.76), (12.23, 0.72)),
        },
        Part::Thick {
            width: 0.89,
            part: &Part::Line((2.13, 0.30), (0.54, 2.43)),
        },
        Part::Thick {
            width: 1.60,
            part: &Part::Line((5.14, 0.23), (5.18, 9.67)),
        },
        Part::Thick {
            width: 0.71,
            part: &Part::Line((2.73, 9.71), (7.46, 9.32)),
        },
        Part::Thick {
            width: 1.08,
            part: &Part::Line((8.03, 0.91), (14.91, 0.77)),
        },
        Part::Thick {
            width: 1.06,
            part: &Part::Line((12.68, 1.24), (12.69, 9.86)),
        },
        Part::Thick {
            width: 1.12,
            part: &Part::Line((10.31, 9.33), (14.92, 9.52)),
        },
    ],
};

/// Значок для вида кнопки заголовка дорожки, если он уже описан таблицей.
pub fn for_kind(kind: TimelineIconKind) -> Option<&'static Glyph> {
    match kind {
        TimelineIconKind::Film => Some(&FILM),
        TimelineIconKind::Lock => Some(&LOCK),
        TimelineIconKind::Eye => Some(&EYE),
        TimelineIconKind::Volume => Some(&VOLUME),
        TimelineIconKind::More => Some(&MORE),
        TimelineIconKind::TextTrack => Some(&TEXT_TRACK),
        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
    ("film", &FILM),
    ("lock", &LOCK),
    ("eye", &EYE),
    ("volume", &VOLUME),
    ("more", &MORE),
    ("text_track", &TEXT_TRACK),
];
