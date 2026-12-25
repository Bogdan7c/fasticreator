//! Значки вкладок библиотеки, измеренные по эталону 9.5.0.4050 (см. `docs/ui-parity-measurements.md`).
//!
//! У вкладки два вида: контурный в покое и залитый, когда вкладка выбрана. У Audio и Stickers
//! выбранное состояние в эталоне не снято, поэтому они остаются контурными (см. `docs/icon-parity.md`).
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`).
//! Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::icons::{IconKind, IconState};

/// Вкладка Media в покое: контурная рамка с треугольником «play».
pub const MEDIA: Glyph = Glyph {
    name: "media",
    width: 18.0,
    height: 14.0,
    stroke: 1.39,
    parts: &[
        Part::Outline(&[(1.38, 0.84), (16.60, 1.01), (16.65, 13.15), (1.40, 13.00)]),
        Part::Fill(&[(7.17, 4.13), (7.34, 9.99), (12.53, 6.95)]),
    ],
};

/// Вкладка Audio: круг с нотой, разомкнутый справа сверху.
pub const AUDIO: Glyph = Glyph {
    name: "audio",
    width: 16.0,
    height: 16.0,
    stroke: 1.44,
    parts: &[
        Part::Arc {
            center: (7.69, 8.02),
            radius: 7.19,
            from_deg: -26.6,
            to_deg: 271.3,
        },
        Part::Ring {
            center: (7.73, 7.99),
            radius: 2.16,
        },
        Part::Thick {
            width: 1.32,
            part: &Part::Line((9.77, 0.26), (9.71, 9.04)),
        },
        Part::Path(&[(10.46, 0.98), (11.66, 1.98), (13.38, 3.37)]),
    ],
};

/// Вкладка Text: буквы «TI» с засечками.
// 3.14 в траектории ниже — измеренная координата глифа, а не число π; менять её нельзя:
// это сдвинет отрисовку и золотые снимки, поэтому подавляем lint только на этом glyph.
#[allow(clippy::approx_constant)]
pub const TEXT: Glyph = Glyph {
    name: "text",
    width: 16.0,
    height: 14.0,
    stroke: 1.33,
    parts: &[
        Part::Path(&[(0.92, 3.28), (0.86, 1.37), (9.16, 1.39), (9.03, 3.14)]),
        Part::Thick {
            width: 1.28,
            part: &Part::Line((4.93, 0.66), (5.02, 13.41)),
        },
        Part::Thick {
            width: 1.23,
            part: &Part::Line((3.00, 12.68), (6.91, 12.51)),
        },
        Part::Thick {
            width: 1.28,
            part: &Part::Line((11.76, 1.32), (15.58, 1.45)),
        },
        Part::Thick {
            width: 1.40,
            part: &Part::Line((13.65, 1.55), (13.62, 13.14)),
        },
        Part::Thick {
            width: 1.18,
            part: &Part::Line((11.76, 12.69), (15.61, 12.53)),
        },
    ],
};

/// Вкладка Stickers: круг с отогнутым уголком.
pub const STICKERS: Glyph = Glyph {
    name: "stickers",
    width: 16.0,
    height: 16.0,
    stroke: 1.32,
    parts: &[
        Part::Ring {
            center: (7.99, 8.24),
            radius: 7.04,
        },
        Part::Path(&[
            (2.64, 2.62),
            (7.88, 0.29),
            (9.90, 6.58),
            (16.00, 8.00),
            (9.07, -0.03),
        ]),
    ],
};

/// Вкладка Effects: контур звезды с искрой.
pub const EFFECTS: Glyph = Glyph {
    name: "effects",
    width: 17.0,
    height: 18.0,
    stroke: 1.34,
    parts: &[Part::Outline(&[
        (2.25, 2.69),
        (7.13, 4.09),
        (11.55, 1.21),
        (11.76, 6.48),
        (15.77, 9.87),
        (10.18, 12.43),
        (14.87, 15.73),
        (8.29, 15.87),
        (7.26, 14.45),
        (6.05, 12.76),
        (0.86, 12.48),
        (3.57, 7.89),
    ])],
};

/// Вкладка Transitions: два треугольника остриями друг к другу.
pub const TRANSITIONS: Glyph = Glyph {
    name: "transitions",
    width: 16.0,
    height: 14.0,
    stroke: 1.26,
    parts: &[
        Part::Outline(&[(1.11, 0.40), (1.11, 13.60), (8.10, 6.96)]),
        Part::Outline(&[(14.87, 0.40), (14.89, 13.65), (7.90, 7.05)]),
    ],
};

/// Вкладка Graphics: квадрат, из-за которого выглядывает круг.
pub const GRAPHICS: Glyph = Glyph {
    name: "graphics",
    width: 17.0,
    height: 17.0,
    stroke: 1.4,
    parts: &[
        Part::Arc {
            center: (11.0, 11.0),
            radius: 5.1,
            from_deg: -80.0,
            to_deg: 170.0,
        },
        Part::Frame {
            min: (1.0, 1.0),
            max: (10.0, 10.0),
            radius: 1.2,
        },
    ],
};

/// Вкладка Graphics выбрана: обе фигуры залиты, между ними просвет.
pub const GRAPHICS_ACTIVE: Glyph = Glyph {
    name: "graphics_active",
    width: 17.0,
    height: 17.0,
    stroke: 1.4,
    parts: &[
        Part::Disc {
            center: (11.0, 11.0),
            radius: 5.7,
        },
        Part::Cut(&Part::Block {
            min: (0.0, 0.0),
            max: (11.4, 11.4),
            radius: 1.8,
        }),
        Part::Block {
            min: (0.3, 0.3),
            max: (10.2, 10.2),
            radius: 1.5,
        },
    ],
};

/// Вкладка Captions: рамка экрана со строками субтитров.
pub const CAPTIONS: Glyph = Glyph {
    name: "captions",
    width: 17.0,
    height: 14.0,
    stroke: 1.54,
    parts: &[
        Part::Outline(&[(1.28, 1.03), (16.12, 1.05), (16.06, 12.93), (1.32, 13.01)]),
        Part::Thick {
            width: 1.37,
            part: &Part::Line((2.95, 7.74), (14.53, 7.81)),
        },
        Part::Line((6.01, 10.18), (14.48, 10.17)),
        Part::Thick {
            width: 1.68,
            part: &Part::Line((4.66, 9.72), (3.24, 10.73)),
        },
    ],
};

/// Вкладка Media выбрана: залитая рамка с вырезом-треугольником.
pub const MEDIA_ACTIVE: Glyph = Glyph {
    name: "media_active",
    width: 18.0,
    height: 14.0,
    stroke: 1.49,
    parts: &[
        Part::Block {
            min: (0.86, 0.48),
            max: (17.17, 13.50),
            radius: 1.11,
        },
        Part::Cut(&Part::Fill(&[(7.52, 4.15), (7.39, 9.88), (12.27, 6.99)])),
    ],
};

/// Вкладка Text выбрана: жирные буквы «TI».
pub const TEXT_ACTIVE: Glyph = Glyph {
    name: "text_active",
    width: 17.0,
    height: 14.0,
    stroke: 1.61,
    parts: &[
        Part::Block {
            min: (0.89, 0.06),
            max: (11.01, 1.96),
            radius: 0.36,
        },
        Part::Block {
            min: (4.93, 1.31),
            max: (6.93, 12.31),
            radius: 0.23,
        },
        Part::Block {
            min: (3.37, 12.02),
            max: (8.53, 13.97),
            radius: 1.63,
        },
        Part::Block {
            min: (12.54, -0.02),
            max: (17.09, 2.12),
            radius: 1.61,
        },
        Part::Block {
            min: (13.89, 1.89),
            max: (15.84, 11.96),
            radius: 1.23,
        },
        Part::Block {
            min: (12.53, 11.85),
            max: (17.07, 14.07),
            radius: 1.34,
        },
        Part::Block {
            min: (0.72, 1.91),
            max: (2.20, 3.01),
            radius: -0.40,
        },
        Part::Block {
            min: (9.58, 1.57),
            max: (11.12, 3.05),
            radius: 1.08,
        },
    ],
};

/// Вкладка Effects выбрана: залитая звезда.
pub const EFFECTS_ACTIVE: Glyph = Glyph {
    name: "effects_active",
    width: 17.0,
    height: 18.0,
    stroke: 1.60,
    parts: &[Part::Fill(&[
        (1.60, 1.82),
        (7.05, 3.34),
        (12.03, 0.32),
        (12.49, 6.24),
        (16.81, 10.05),
        (9.13, 13.63),
        (11.49, 12.26),
        (9.74, 17.23),
        (8.60, 17.24),
        (5.81, 13.47),
        (-0.11, 12.77),
        (2.92, 7.89),
    ])],
};

/// Вкладка Transitions выбрана: каждая половина «бабочки» залита наполовину.
pub const TRANSITIONS_ACTIVE: Glyph = Glyph {
    name: "transitions_active",
    width: 16.0,
    height: 14.0,
    stroke: 1.23,
    parts: &[
        Part::Fill(&[(0.74, -0.78), (0.38, 11.73), (7.08, 5.17)]),
        Part::Path(&[(1.30, 10.00), (1.19, 13.53), (8.87, 6.14)]),
        Part::Fill(&[(15.27, 14.84), (15.52, 2.49), (8.92, 8.67)]),
        Part::Path(&[(14.89, 4.57), (14.79, 0.51), (8.54, 6.47)]),
    ],
};

/// Вкладка Captions выбрана: залитая рамка с вырезами-строками.
pub const CAPTIONS_ACTIVE: Glyph = Glyph {
    name: "captions_active",
    width: 17.0,
    height: 14.0,
    stroke: 1.50,
    parts: &[
        Part::Block {
            min: (0.88, 0.41),
            max: (16.53, 13.59),
            radius: 0.49,
        },
        Part::Cut(&Part::Block {
            min: (2.94, 7.19),
            max: (14.34, 8.25),
            radius: 1.90,
        }),
        Part::Cut(&Part::Block {
            min: (3.00, 9.59),
            max: (5.07, 10.68),
            radius: -1.14,
        }),
        Part::Cut(&Part::Block {
            min: (5.91, 9.53),
            max: (14.39, 10.74),
            radius: 1.48,
        }),
    ],
};

/// Значок вкладки для заданного состояния: выбранная вкладка берёт залитый вид, если он измерен.
pub fn for_kind(kind: IconKind, state: IconState) -> Option<&'static Glyph> {
    if state == IconState::Active {
        let active = match kind {
            IconKind::Media => Some(&MEDIA_ACTIVE),
            IconKind::Text => Some(&TEXT_ACTIVE),
            IconKind::Graphics => Some(&GRAPHICS_ACTIVE),
            IconKind::Effects => Some(&EFFECTS_ACTIVE),
            IconKind::Transitions => Some(&TRANSITIONS_ACTIVE),
            IconKind::Captions => Some(&CAPTIONS_ACTIVE),
            _ => None,
        };
        if active.is_some() {
            return active;
        }
    }
    match kind {
        IconKind::Media => Some(&MEDIA),
        IconKind::Audio => Some(&AUDIO),
        IconKind::Text => Some(&TEXT),
        IconKind::Stickers => Some(&STICKERS),
        IconKind::Graphics => Some(&GRAPHICS),
        IconKind::Effects => Some(&EFFECTS),
        IconKind::Transitions => Some(&TRANSITIONS),
        IconKind::Captions => Some(&CAPTIONS),
        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[
    ("media", &MEDIA),
    ("audio", &AUDIO),
    ("text", &TEXT),
    ("stickers", &STICKERS),
    ("graphics", &GRAPHICS),
    ("effects", &EFFECTS),
    ("transitions", &TRANSITIONS),
    ("captions", &CAPTIONS),
    ("media_active", &MEDIA_ACTIVE),
    ("text_active", &TEXT_ACTIVE),
    ("graphics_active", &GRAPHICS_ACTIVE),
    ("effects_active", &EFFECTS_ACTIVE),
    ("transitions_active", &TRANSITIONS_ACTIVE),
    ("captions_active", &CAPTIONS_ACTIVE),
];
