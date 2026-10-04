//! Значки тулбара таймлайна, измеренные по эталону 9.5.0.4050 (см. `docs/ui-parity-measurements.md`).
//!
//! Числа не подбирались на глаз: они получены подгонкой штрихов под пиксели настоящего окна
//! (`tools/icon-fit`), ошибка каждого значка записана в `docs/icon-parity.md`. Координаты — в
//! точках внутри рамки значка, формат описан в [`crate::glyph`].

use crate::glyph::{Glyph, Part};
use crate::timeline_icons::TimelineIconKind;

/// Стрелка выбора: контур курсора с хвостом.
pub const CURSOR: Glyph = Glyph {
    name: "cursor",
    width: 12.0,
    height: 14.0,
    stroke: 1.51,
    parts: &[Part::Outline(&[
        (1.57, 1.09),
        (2.27, 11.37),
        (5.01, 9.85),
        (6.83, 12.95),
        (9.28, 11.51),
        (7.49, 8.46),
        (10.40, 6.70),
    ])],
};

/// Отмена: стрелка влево и петля вправо.
pub const UNDO: Glyph = Glyph {
    name: "undo",
    width: 12.0,
    height: 13.0,
    stroke: 1.54,
    parts: &[
        Part::Path(&[(4.25, 0.45), (0.73, 4.00), (4.25, 7.55)]),
        Part::Path(&[(0.60, 4.00), (7.25, 4.00)]),
        Part::Arc {
            center: (7.25, 8.00),
            radius: 4.00,
            from_deg: -89.8,
            to_deg: 90.2,
        },
        Part::Path(&[(7.50, 12.00), (0.23, 12.00)]),
    ],
};

/// Повтор: зеркало отмены.
pub const REDO: Glyph = Glyph {
    name: "redo",
    width: 12.0,
    height: 13.0,
    stroke: 1.54,
    parts: &[
        Part::Path(&[(7.75, 0.45), (11.27, 4.00), (7.75, 7.55)]),
        Part::Path(&[(11.40, 4.00), (4.75, 4.00)]),
        Part::Arc {
            center: (4.75, 8.00),
            radius: 4.00,
            from_deg: 89.8,
            to_deg: 269.8,
        },
        Part::Path(&[(4.50, 12.00), (11.77, 12.00)]),
    ],
};

/// Разрез: две скобки `][`, между ними зазор.
pub const SPLIT: Glyph = Glyph {
    name: "split",
    width: 12.0,
    height: 12.0,
    stroke: 1.70,
    parts: &[
        Part::Path(&[(0.50, 1.00), (4.00, 1.00), (4.00, 11.00), (0.50, 11.00)]),
        Part::Path(&[(11.50, 1.00), (8.00, 1.00), (8.00, 11.00), (11.50, 11.00)]),
    ],
};

/// Разрез с удалением левой части: левая скобка приглушена и пунктирна.
pub const SPLIT_LEFT: Glyph = Glyph {
    name: "split_left",
    width: 11.0,
    height: 12.0,
    stroke: 1.70,
    parts: &[
        Part::Faded {
            alpha: 0.38,
            part: &Part::Path(&[(-0.50, 1.00), (3.50, 1.00)]),
        },
        Part::Faded {
            alpha: 0.38,
            part: &Part::Path(&[(-0.50, 11.00), (3.50, 11.00)]),
        },
        Part::Faded {
            alpha: 0.36,
            part: &Part::Block {
                min: (2.25, 1.25),
                max: (3.75, 3.25),
                radius: 0.00,
            },
        },
        Part::Faded {
            alpha: 0.36,
            part: &Part::Block {
                min: (2.25, 4.60),
                max: (3.75, 7.40),
                radius: 0.00,
            },
        },
        Part::Faded {
            alpha: 0.36,
            part: &Part::Block {
                min: (2.25, 8.75),
                max: (3.75, 10.75),
                radius: 0.00,
            },
        },
        Part::Path(&[(10.50, 1.00), (7.00, 1.00), (7.00, 11.00), (10.50, 11.00)]),
    ],
};

/// Разрез с удалением правой части: правая скобка приглушена и пунктирна.
pub const SPLIT_RIGHT: Glyph = Glyph {
    name: "split_right",
    width: 11.0,
    height: 12.0,
    stroke: 1.70,
    parts: &[
        Part::Path(&[(0.50, 1.00), (4.00, 1.00), (4.00, 11.00), (0.50, 11.00)]),
        Part::Faded {
            alpha: 0.38,
            part: &Part::Path(&[(11.50, 1.00), (7.50, 1.00)]),
        },
        Part::Faded {
            alpha: 0.38,
            part: &Part::Path(&[(11.50, 11.00), (7.50, 11.00)]),
        },
        Part::Faded {
            alpha: 0.36,
            part: &Part::Block {
                min: (7.25, 1.25),
                max: (8.75, 3.25),
                radius: 0.00,
            },
        },
        Part::Faded {
            alpha: 0.36,
            part: &Part::Block {
                min: (7.25, 4.60),
                max: (8.75, 7.40),
                radius: 0.00,
            },
        },
        Part::Faded {
            alpha: 0.36,
            part: &Part::Block {
                min: (7.25, 8.75),
                max: (8.75, 10.75),
                radius: 0.00,
            },
        },
    ],
};

/// Корзина: крышка с ручкой и трапециевидный корпус.
pub const DELETE: Glyph = Glyph {
    name: "delete",
    width: 14.0,
    height: 14.0,
    stroke: 1.52,
    parts: &[
        Part::Line((0.40, 3.50), (13.60, 3.50)),
        Part::Block {
            min: (4.50, 0.25),
            max: (9.50, 1.75),
            radius: 0.00,
        },
        Part::Path(&[
            (2.92, 2.72),
            (3.51, 12.56),
            (4.24, 12.94),
            (9.64, 13.06),
            (10.46, 12.68),
            (11.08, 2.99),
        ]),
    ],
};

/// Маркер: пятиугольник-«щит» остриём вниз.
pub const MARKER: Glyph = Glyph {
    name: "marker",
    width: 12.0,
    height: 14.0,
    stroke: 1.50,
    parts: &[Part::Outline(&[
        (1.56, 1.07),
        (10.44, 1.01),
        (10.50, 9.00),
        (6.00, 12.52),
        (1.50, 9.00),
    ])],
};

/// Плюс «добавить»: два толстых штриха.
pub const ADD: Glyph = Glyph {
    name: "add",
    width: 12.0,
    height: 12.0,
    stroke: 1.70,
    parts: &[
        Part::Line((0.00, 6.00), (12.00, 6.00)),
        Part::Line((6.00, 0.00), (6.00, 12.00)),
    ],
};

/// Шеврон выпадающего списка.
pub const CHEVRON_DOWN: Glyph = Glyph {
    name: "chevron_down",
    width: 7.0,
    height: 4.0,
    stroke: 1.86,
    parts: &[Part::Path(&[(0.25, 0.10), (3.91, 3.35), (7.00, 0.35)])],
};

/// Магнит главной дорожки: две «таблетки» с перемычкой и пазом.
pub const MAGNET: Glyph = Glyph {
    name: "magnet",
    width: 18.0,
    height: 8.0,
    stroke: 1.50,
    parts: &[
        Part::Block {
            min: (0.13, 0.00),
            max: (5.75, 8.00),
            radius: 3.00,
        },
        Part::Block {
            min: (11.12, 0.12),
            max: (17.88, 7.88),
            radius: 2.28,
        },
        Part::Cut(&Part::Block {
            min: (11.50, 3.00),
            max: (15.00, 5.00),
            radius: 0.00,
        }),
        Part::Faded {
            alpha: 0.25,
            part: &Part::Block {
                min: (11.88, 3.00),
                max: (15.00, 5.00),
                radius: 0.00,
            },
        },
        Part::Faded {
            alpha: 0.75,
            part: &Part::Block {
                min: (6.06, 3.00),
                max: (11.37, 5.00),
                radius: 0.75,
            },
        },
        Part::Block {
            min: (7.25, 2.50),
            max: (9.00, 3.80),
            radius: 0.00,
        },
        Part::Block {
            min: (7.25, 4.20),
            max: (9.00, 5.50),
            radius: 0.00,
        },
    ],
};

/// Авто-привязка: блок с поперечным швом и лучами сверху и снизу.
pub const SNAP: Glyph = Glyph {
    name: "snap",
    width: 18.0,
    height: 18.0,
    stroke: 1.50,
    parts: &[
        Part::Block {
            min: (0.24, 5.24),
            max: (8.09, 12.88),
            radius: 1.86,
        },
        Part::Faded {
            alpha: 0.45,
            part: &Part::Block {
                min: (5.75, 5.00),
                max: (12.25, 13.00),
                radius: 1.00,
            },
        },
        Part::Block {
            min: (9.94, 5.12),
            max: (17.76, 12.88),
            radius: 1.86,
        },
        Part::Line((9.00, 0.63), (9.00, 3.50)),
        Part::Line((9.00, 14.50), (9.00, 17.37)),
        Part::Thick {
            width: 3.06,
            part: &Part::Line((4.81, 3.50), (5.75, 2.31)),
        },
        Part::Thick {
            width: 3.06,
            part: &Part::Line((13.19, 3.50), (12.25, 2.31)),
        },
        Part::Thick {
            width: 3.06,
            part: &Part::Line((4.81, 14.50), (5.75, 15.69)),
        },
        Part::Thick {
            width: 3.06,
            part: &Part::Line((13.19, 14.50), (12.25, 15.69)),
        },
    ],
};

/// Связь клипов: два скоба-крюка и перемычка.
pub const LINK: Glyph = Glyph {
    name: "link",
    width: 18.0,
    height: 8.0,
    stroke: 1.50,
    parts: &[
        Part::Block {
            min: (0.25, 1.00),
            max: (4.25, 7.00),
            radius: 1.50,
        },
        Part::Block {
            min: (0.50, 0.50),
            max: (7.56, 2.00),
            radius: 0.50,
        },
        Part::Block {
            min: (0.50, 6.00),
            max: (7.56, 7.50),
            radius: 0.50,
        },
        Part::Block {
            min: (13.75, 1.12),
            max: (17.75, 6.88),
            radius: 1.00,
        },
        Part::Block {
            min: (10.44, 0.50),
            max: (17.50, 2.00),
            radius: 0.50,
        },
        Part::Block {
            min: (10.44, 6.00),
            max: (17.50, 7.50),
            radius: 0.50,
        },
        Part::Faded {
            alpha: 0.75,
            part: &Part::Block {
                min: (5.19, 3.00),
                max: (12.81, 5.00),
                radius: 0.99,
            },
        },
    ],
};

/// Микрофон: капсула, чашка и ножка.
pub const MIC: Glyph = Glyph {
    name: "mic",
    width: 12.0,
    height: 15.0,
    stroke: 1.55,
    parts: &[
        Part::Outline(&[
            (4.16, 1.93),
            (5.68, 0.88),
            (7.50, 1.60),
            (6.62, 1.12),
            (7.90, 2.00),
            (8.04, 6.19),
            (7.71, 7.75),
            (6.10, 8.62),
            (4.47, 7.94),
            (3.90, 6.06),
        ]),
        Part::Arc {
            center: (5.95, 6.42),
            radius: 5.08,
            from_deg: 2.6,
            to_deg: 179.3,
        },
        Part::Thick {
            width: 1.50,
            part: &Part::Line((5.97, 11.44), (6.06, 14.11)),
        },
    ],
};

/// Уменьшение масштаба: лупа с минусом.
pub const ZOOM_OUT: Glyph = Glyph {
    name: "zoom_out",
    width: 14.0,
    height: 14.0,
    stroke: 1.50,
    parts: &[
        Part::Ring {
            center: (7.00, 7.00),
            radius: 6.19,
        },
        Part::Thick {
            width: 1.70,
            part: &Part::Line((4.43, 7.00), (9.57, 7.00)),
        },
        Part::Line((11.39, 11.54), (13.47, 13.38)),
    ],
};

/// Увеличение масштаба: лупа с плюсом.
pub const ZOOM_IN: Glyph = Glyph {
    name: "zoom_in",
    width: 14.0,
    height: 14.0,
    stroke: 1.50,
    parts: &[
        Part::Ring {
            center: (7.00, 7.00),
            radius: 6.19,
        },
        Part::Thick {
            width: 1.20,
            part: &Part::Line((4.30, 7.00), (9.70, 7.00)),
        },
        Part::Thick {
            width: 1.70,
            part: &Part::Line((7.00, 4.50), (7.00, 9.50)),
        },
        Part::Line((11.39, 11.54), (13.47, 13.38)),
    ],
};

/// По ширине окна: линейка с засечками и маленькой лупой.
pub const FIT_WIDTH: Glyph = Glyph {
    name: "fit_width",
    width: 18.0,
    height: 13.0,
    stroke: 1.51,
    parts: &[
        Part::Path(&[(1.00, 7.75), (1.06, 1.05), (16.93, 1.05), (17.04, 6.75)]),
        Part::Path(&[(0.75, 7.90), (4.52, 8.05)]),
        Part::Path(&[(15.12, 8.30), (17.50, 7.30)]),
        Part::Line((4.50, 1.50), (4.50, 5.25)),
        Part::Line((9.00, 1.50), (9.00, 3.50)),
        Part::Line((13.50, 1.50), (13.50, 4.50)),
        Part::Ring {
            center: (9.64, 8.64),
            radius: 2.61,
        },
        Part::Line((10.86, 9.80), (13.05, 12.05)),
    ],
};

/// Ось превью: две скобки, центральная линия и курсор.
pub const PREVIEW_AXIS: Glyph = Glyph {
    name: "preview_axis",
    width: 21.0,
    height: 16.0,
    stroke: 1.45,
    parts: &[
        Part::Path(&[(7.80, 3.97), (2.15, 4.03), (2.15, 9.97), (7.80, 10.03)]),
        Part::Thick {
            width: 1.70,
            part: &Part::Line((10.00, 0.50), (10.00, 13.50)),
        },
        Part::Path(&[(12.24, 3.97), (17.78, 4.03), (18.13, 8.68)]),
        Part::Fill(&[
            (12.38, 8.00),
            (12.75, 14.56),
            (14.29, 13.55),
            (15.93, 15.53),
            (17.18, 14.56),
            (16.22, 12.70),
            (17.81, 11.30),
        ]),
    ],
};

/// Кадрирование: два сдвинутых угла рамки и стрелка.
pub const CROP: Glyph = Glyph {
    name: "crop",
    width: 16.0,
    height: 16.0,
    stroke: 1.41,
    parts: &[
        Part::Path(&[(3.65, 0.75), (1.16, 3.00), (13.00, 3.00), (13.00, 9.50)]),
        Part::Path(&[(3.00, 6.50), (3.00, 13.00), (15.38, 13.00)]),
        Part::Thick {
            width: 1.50,
            part: &Part::Line((13.00, 13.00), (13.00, 15.50)),
        },
        Part::Faded {
            alpha: 0.32,
            part: &Part::Thick {
                width: 1.77,
                part: &Part::Line((5.58, 10.48), (10.45, 5.30)),
            },
        },
    ],
};

/// Значок для вида кнопки тулбара, если он уже описан таблицей.
pub fn for_kind(kind: TimelineIconKind) -> Option<&'static Glyph> {
    match kind {
        TimelineIconKind::Cursor => Some(&CURSOR),
        TimelineIconKind::Undo => Some(&UNDO),
        TimelineIconKind::Redo => Some(&REDO),
        TimelineIconKind::Split => Some(&SPLIT),
        TimelineIconKind::SplitLeft => Some(&SPLIT_LEFT),
        TimelineIconKind::SplitRight => Some(&SPLIT_RIGHT),
        TimelineIconKind::Delete => Some(&DELETE),
        TimelineIconKind::Marker => Some(&MARKER),
        TimelineIconKind::Magnet => Some(&MAGNET),
        TimelineIconKind::Snap => Some(&SNAP),
        TimelineIconKind::Link => Some(&LINK),
        TimelineIconKind::Mic => Some(&MIC),
        TimelineIconKind::ZoomOut => Some(&ZOOM_OUT),
        TimelineIconKind::ZoomIn => Some(&ZOOM_IN),
        TimelineIconKind::Fit => Some(&FIT_WIDTH),
        TimelineIconKind::PreviewAxis => Some(&PREVIEW_AXIS),
        TimelineIconKind::Crop => Some(&CROP),
        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
    ("cursor", &CURSOR),
    ("undo", &UNDO),
    ("redo", &REDO),
    ("split", &SPLIT),
    ("split_left", &SPLIT_LEFT),
    ("split_right", &SPLIT_RIGHT),
    ("delete", &DELETE),
    ("marker", &MARKER),
    ("add", &ADD),
    ("chevron_down", &CHEVRON_DOWN),
    ("magnet", &MAGNET),
    ("snap", &SNAP),
    ("link", &LINK),
    ("mic", &MIC),
    ("zoom_out", &ZOOM_OUT),
    ("zoom_in", &ZOOM_IN),
    ("fit_width", &FIT_WIDTH),
    ("preview_axis", &PREVIEW_AXIS),
    ("crop", &CROP),
];
