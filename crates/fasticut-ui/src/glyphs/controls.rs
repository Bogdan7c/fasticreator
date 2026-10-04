//! Значки общих кнопок (пауза транспорта, сброс в инспекторе), измеренные по эталону 9.5.0.4050
//! (см. `docs/ui-parity-measurements.md`).
//!
//! Получены подгонкой штрихов под пиксели настоящего окна (`tools/icon-fit`); ошибка каждого
//! значка записана в `docs/icon-parity.md`. Координаты — в точках внутри рамки значка.

use crate::glyph::{Glyph, Part};
use crate::icons::IconKind;

/// Пауза: две вертикальные полосы.
pub const PAUSE: Glyph = Glyph {
    name: "pause",
    width: 8.0,
    height: 12.0,
    stroke: 1.40,
    parts: &[
        Part::Block {
            min: (0.25, 0.80),
            max: (2.20, 11.20),
            radius: 0.00,
        },
        Part::Block {
            min: (5.80, 0.80),
            max: (7.75, 11.20),
            radius: 0.00,
        },
    ],
};

/// Сброс: круговая стрелка против часовой.
pub const RESET: Glyph = Glyph {
    name: "reset",
    width: 12.0,
    height: 13.0,
    stroke: 1.20,
    parts: &[
        Part::Arc {
            center: (5.94, 6.08),
            radius: 5.42,
            from_deg: 204.3,
            to_deg: 518.9,
        },
        Part::Thick {
            width: 0.40,
            part: &Part::Line((4.48, 6.11), (1.45, 5.25)),
        },
        Part::Path(&[(2.42, 1.60), (0.43, 5.78), (4.37, 5.26)]),
    ],
};

/// Значок для вида кнопки, если он уже описан таблицей.
pub fn for_kind(kind: IconKind) -> Option<&'static Glyph> {
    match kind {
        IconKind::Pause => Some(&PAUSE),
        IconKind::Reset => Some(&RESET),
        _ => None,
    }
}

/// Все значки этого модуля по именам: по ним строится лист сверки с эталоном.
pub const ALL: &[(&str, &Glyph)] = &[("pause", &PAUSE), ("reset", &RESET)];
