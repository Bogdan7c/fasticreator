//! Что панель знает о стабилизации выделенного клипа.
use crate::model::steadiness::Steadiness;

#[derive(Debug, Clone, Default, PartialEq)]
pub enum SteadyView {
    /// Клип о ней не просил или выделено не одно и то же.
    #[default]
    Absent,
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    Ready {
        /// Во сколько раз приближена картинка.
        zoom: f32,
        /// Стоит ли кадр, если об этом просили.
        holding: Holding,
        /// На скольких процентах клипа держаться не за что.
        unseen: f32,
    },
    Failed(String),
}

/// Что с краями, которых камера не сняла.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum EdgesView {
    /// Всё, что можно было достроить, готово, или об этом не просили.
    #[default]
    Settled,
    /// Готовая доля, от нуля до единицы.
    Working(f32),
    /// Фоновый счёт выключен: края достроит экспорт.
    OnExport,
    Failed,
}

/// Вышло ли удержать кадр на месте.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Holding {
    /// Стоит, или об этом не просили.
    Held,
    /// Встанет, если разрешить приблизить картинку на столько процентов.
    Needs(f32),
    /// Не поможет и самое большое приближение.
    Impossible,
}

impl Holding {
    /// `hold_zoom` — во сколько раз приближённая картинка встала бы на место.
    pub fn of(hold_zoom: Option<f64>) -> Self {
        let Some(zoom) = hold_zoom else {
            return Self::Held;
        };
        // Округляем вверх: с меньшим числом кадр снова поплыл бы.
        let percent = ((zoom - 1.0) * 100.0).ceil() as f32;
        if Steadiness::ZOOMS.contains(&percent) {
            Self::Needs(percent)
        } else {
            Self::Impossible
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_offered_zoom_is_always_enough_and_allowed() {
        assert_eq!(Holding::of(None), Holding::Held);
        assert_eq!(Holding::of(Some(1.431)), Holding::Needs(44.0));
        assert_eq!(Holding::of(Some(1.601)), Holding::Impossible);
        assert_eq!(Holding::of(Some(f64::INFINITY)), Holding::Impossible);
    }
}
