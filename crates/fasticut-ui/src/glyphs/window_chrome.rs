//! Значки верхней панели, окна и транспорта превью, измеренные по эталону 9.5.0.4050
//! (см. `docs/ui-parity-measurements.md`).
//!
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`); ошибка каждого
//! значка записана в `docs/icon-parity.md`. Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::icons::IconKind;

/// Макет окна: рамка с горизонтальным и коротким вертикальным разделителями.
pub const LAYOUT: Glyph = Glyph {
    name: "layout",
    width: 18.0,
    height: 14.0,
    stroke: 1.33,
    parts: &[
        Part::Outline(&[(0.93, 1.15), (17.07, 1.15), (17.08, 12.85), (0.92, 12.85)]),
        Part::Thick {
            width: 1.40,
            part: &Part::Line((0.30, 8.13), (17.20, 8.00)),
        },
        Part::Thick {
            width: 1.40,
            part: &Part::Line((12.45, 7.75), (12.20, 13.47)),
        },
    ],
};

/// Клавиатура: рамка с двумя рядами клавиш.
pub const KEYBOARD: Glyph = Glyph {
    name: "keyboard",
    width: 18.0,
    height: 14.0,
    stroke: 1.33,
    parts: &[
        Part::Outline(&[(0.93, 1.15), (17.07, 1.15), (17.08, 12.85), (0.92, 12.85)]),
        Part::Block {
            min: (3.48, 4.77),
            max: (4.90, 6.35),
            radius: 1.00,
        },
        Part::Block {
            min: (6.25, 4.90),
            max: (7.90, 6.10),
            radius: 0.00,
        },
        Part::Block {
            min: (9.60, 4.90),
            max: (14.50, 6.10),
            radius: 0.00,
        },
        Part::Block {
            min: (3.42, 8.87),
            max: (14.58, 10.13),
            radius: 1.00,
        },
    ],
};

/// Свернуть окно: плоская полоса.
pub const MINIMIZE: Glyph = Glyph {
    name: "minimize",
    width: 10.0,
    height: 2.0,
    stroke: 1.40,
    parts: &[Part::Thick {
        width: 2.00,
        part: &Part::Line((0.00, 1.00), (10.00, 1.00)),
    }],
};

/// Развернуть окно: квадрат с тонкой линией.
pub const MAXIMIZE: Glyph = Glyph {
    name: "maximize",
    width: 10.0,
    height: 10.0,
    stroke: 1.02,
    parts: &[Part::Outline(&[
        (0.45, 0.45),
        (9.55, 0.45),
        (9.55, 9.55),
        (0.45, 9.55),
    ])],
};

/// Закрыть окно: две диагонали.
pub const CLOSE: Glyph = Glyph {
    name: "close",
    width: 10.0,
    height: 10.0,
    stroke: 1.40,
    parts: &[
        Part::Thick {
            width: 0.90,
            part: &Part::Line((0.60, 0.60), (9.40, 9.40)),
        },
        Part::Thick {
            width: 0.90,
            part: &Part::Line((9.40, 0.60), (0.60, 9.40)),
        },
    ],
};

/// Меню: три горизонтальные полосы.
pub const MENU_BARS: Glyph = Glyph {
    name: "menu_bars",
    width: 14.0,
    height: 11.0,
    stroke: 1.40,
    parts: &[
        Part::Line((0.62, 0.62), (13.38, 0.76)),
        Part::Line((0.62, 5.37), (13.38, 5.25)),
        Part::Line((0.62, 9.87), (13.38, 10.00)),
    ],
};

/// Воспроизведение: закрашенный треугольник.
pub const PLAY: Glyph = Glyph {
    name: "play",
    width: 9.0,
    height: 12.0,
    stroke: 1.40,
    parts: &[Part::Fill(&[(-0.14, -0.37), (-0.24, 12.43), (9.54, 6.00)])],
};

/// Вписать кадр: четыре угла рамки и лупа.
pub const FIT_FRAME: Glyph = Glyph {
    name: "fit_frame",
    width: 16.0,
    height: 16.0,
    stroke: 1.39,
    parts: &[
        Part::Path(&[(0.53, 3.98), (0.40, 0.50), (3.95, 0.50)]),
        Part::Path(&[(12.05, 0.50), (15.59, 0.50), (15.48, 3.98)]),
        Part::Path(&[(0.53, 12.02), (0.40, 15.50), (3.95, 15.50)]),
        Part::Path(&[(12.05, 15.50), (15.59, 15.50), (15.48, 12.02)]),
        Part::Ring {
            center: (7.80, 7.91),
            radius: 4.05,
        },
        Part::Thick {
            width: 1.25,
            part: &Part::Line((10.08, 10.70), (12.84, 12.50)),
        },
    ],
};

/// Значок для вида кнопки, если он уже описан таблицей.
pub fn for_kind(kind: IconKind) -> Option<&'static Glyph> {
    match kind {
        IconKind::Layout => Some(&LAYOUT),
        IconKind::Keyboard => Some(&KEYBOARD),
        IconKind::Minimize => Some(&MINIMIZE),
        IconKind::Maximize => Some(&MAXIMIZE),
        IconKind::Close => Some(&CLOSE),
        IconKind::Menu => Some(&MENU_BARS),
        IconKind::Play => Some(&PLAY),
        IconKind::FitFrame => Some(&FIT_FRAME),
        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
    ("layout", &LAYOUT),
    ("keyboard", &KEYBOARD),
    ("minimize", &MINIMIZE),
    ("maximize", &MAXIMIZE),
    ("close", &CLOSE),
    ("menu_bars", &MENU_BARS),
    ("play", &PLAY),
    ("fit_frame", &FIT_FRAME),
];
