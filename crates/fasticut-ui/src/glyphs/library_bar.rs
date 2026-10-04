//! Значки панели библиотеки (поиск, сортировка, фильтр), измеренные по эталону 9.5.0.4050
//! (см. `docs/ui-parity-measurements.md`).
//!
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`); ошибка каждого
//! значка записана в `docs/icon-parity.md`. Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::icons::IconKind;

/// Поиск: кольцо лупы с коротким хвостиком.
pub const SEARCH: Glyph = Glyph {
    name: "search",
    width: 11.0,
    height: 10.0,
    stroke: 1.10,
    parts: &[
        Part::Ring {
            center: (5.08, 4.59),
            radius: 4.01,
        },
        Part::Thick {
            width: 1.19,
            part: &Part::Line((8.71, 7.79), (9.40, 9.39)),
        },
    ],
};

/// Сортировка: три полосы и стрелка вниз.
pub const SORT: Glyph = Glyph {
    name: "sort",
    width: 13.0,
    height: 11.0,
    stroke: 1.25,
    parts: &[
        Part::Faded {
            alpha: 0.63,
            part: &Part::Block {
                min: (0.74, 0.96),
                max: (7.04, 3.07),
                radius: 2.11,
            },
        },
        Part::Faded {
            alpha: 0.63,
            part: &Part::Block {
                min: (0.85, 4.98),
                max: (6.91, 7.10),
                radius: 0.73,
            },
        },
        Part::Faded {
            alpha: 0.63,
            part: &Part::Block {
                min: (0.75, 8.93),
                max: (7.09, 11.04),
                radius: 1.81,
            },
        },
        Part::Path(&[(9.98, 0.80), (10.10, 11.01), (13.09, 8.16)]),
    ],
};

/// Фильтр: воронка и три линии разной длины.
pub const FILTER: Glyph = Glyph {
    name: "filter",
    width: 15.0,
    height: 10.0,
    stroke: 1.26,
    parts: &[
        Part::Fill(&[
            (0.05, 0.29),
            (8.45, 0.22),
            (5.22, 4.54),
            (5.29, 10.05),
            (3.15, 9.11),
            (3.31, 4.61),
        ]),
        Part::Faded {
            alpha: 0.87,
            part: &Part::Thick {
                width: 1.49,
                part: &Part::Line((7.80, 3.31), (13.93, 3.25)),
            },
        },
        Part::Faded {
            alpha: 0.65,
            part: &Part::Thick {
                width: 1.91,
                part: &Part::Line((7.79, 6.04), (12.52, 5.87)),
            },
        },
        Part::Faded {
            alpha: 0.89,
            part: &Part::Thick {
                width: 1.37,
                part: &Part::Line((7.86, 8.70), (11.62, 8.64)),
            },
        },
    ],
};

/// Значок для вида кнопки панели библиотеки, если он уже описан таблицей.
pub fn for_kind(kind: IconKind) -> Option<&'static Glyph> {
    match kind {
        IconKind::Search => Some(&SEARCH),
        IconKind::Sort => Some(&SORT),
        IconKind::Filter => Some(&FILTER),
        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[("search", &SEARCH), ("sort", &SORT), ("filter", &FILTER)];
