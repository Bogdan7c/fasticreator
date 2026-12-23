//! В каком виде записан цвет картинки. Сами формулы — в крейте `color`, шейдерам отсюда
//! достаются только его постоянные.
use color::Tone;
use gpu::Image;
use std::{fmt::Write as _, sync::LazyLock};

/// Вид цвета. Имена типов совпадают с псевдонимами в `common.wgsl`: по ним эффект говорит,
/// в чём он считает.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Space {
    /// Свет без верхней границы: 1 — белый лист, ярче бывает. Для размытия и усреднения.
    Light,
    /// Тот же свет в шкале глаза, тоже без верхней границы. Для цветокоррекции.
    Grade,
    /// Сигнал экрана от 0 до 1. В нём живёт холст: титры, прозрачность, режимы наложения.
    Screen,
}

impl Space {
    /// Вид цвета картинки по имени её типа в шейдере.
    pub(super) fn of_picture(type_name: &str) -> Option<Self> {
        Self::declared_by(type_name.strip_suffix("Picture")?)
    }

    /// Вид цвета по имени типа в шейдере.
    pub(super) fn declared_by(type_name: &str) -> Option<Self> {
        match type_name {
            "Light" => Some(Self::Light),
            "Grade" => Some(Self::Grade),
            "Screen" => Some(Self::Screen),
            _ => None,
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Grade => "grade",
            Self::Screen => "screen",
        }
    }

    /// Выражение WGSL `color`, переведённое в `wanted`. Одинаковым видам перевод не нужен.
    pub(super) fn convert(self, wanted: Self, color: &str) -> String {
        if self == wanted {
            return color.to_owned();
        }
        // Как свет показывают на экране, важно только на пути к экрану и обратно.
        let tone = if self == Self::Screen || wanted == Self::Screen {
            ", at.tone"
        } else {
            ""
        };
        format!("{}_to_{}({color}{tone})", self.name(), wanted.name())
    }
}

/// Картинка вместе с тем, как понимать её цвет: по отдельности они внутри рендера не ходят.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Picture {
    pub(super) image: Image,
    pub(super) space: Space,
    /// Как её свет покажут на экране.
    pub(super) tone: Tone,
}

impl Picture {
    /// Холст, титр или вложенный монтаж: они уже готовы к показу.
    pub(super) const fn on_screen(image: Image) -> Self {
        Self {
            image,
            space: Space::Screen,
            tone: Tone::SCREEN,
        }
    }
}

/// Постоянные крейта `color` текстом WGSL. Стоят перед `common.wgsl` в каждом шейдере.
pub(super) fn constants() -> &'static str {
    static TEXT: LazyLock<String> = LazyLock::new(|| {
        let numbers = [
            ("SCREEN_GAMMA", color::SCREEN_GAMMA),
            ("KNEE", color::KNEE),
            ("FILM_CONTRAST", color::FILM_CONTRAST),
            ("FILM_MIDDLE", color::FILM_MIDDLE),
            ("FILM_POWER", color::FILM_POWER),
            ("FILM_VIVID", color::FILM_VIVID),
            ("FILM_VIVID_BEND", color::FILM_VIVID_BEND),
            ("REFERENCE_WHITE_NITS", color::REFERENCE_WHITE_NITS),
            ("HDR_PEAK_NITS", color::HDR_PEAK_NITS),
            ("RED_TURN", color::red_turn()),
        ];
        let mut wgsl = String::new();
        for (name, value) in numbers {
            let _ = writeln!(wgsl, "const {name} = {value:?};");
        }
        let [red, green, blue] = color::WORKING.luminance_weights();
        let _ = writeln!(wgsl, "const LUMA = vec3f({red:?}, {green:?}, {blue:?});");
        let to_film = color::conversion(color::WORKING, color::FILM_PRIMARIES);
        let from_film = color::conversion(color::FILM_PRIMARIES, color::WORKING);
        let matrices = [
            ("TO_FILM", to_film),
            ("FROM_FILM", from_film),
            ("LIGHT_TO_CONES", color::TO_CONES),
            ("CONES_TO_LIGHT", color::TO_CONES.inverse()),
            ("CONES_TO_OKLAB", color::CONES_TO_OKLAB),
            ("OKLAB_TO_CONES", color::CONES_TO_OKLAB.inverse()),
        ];
        for (name, matrix) in matrices {
            // WGSL складывает матрицу из столбцов.
            let columns = [0, 1, 2].map(|column| {
                let [red, green, blue] = matrix.rows().map(|row| row[column]);
                format!("vec3f({red:?}, {green:?}, {blue:?})")
            });
            let _ = writeln!(wgsl, "const {name} = mat3x3f({});", columns.join(", "));
        }
        wgsl
    });
    &TEXT
}
