//! Булавки: картинка клипа гнётся вслед за точками, которые к ней прикололи.
use crate::time::MediaTime;

/// Больше булавок видеокарта разом не считает. Предел памяти, а не вкуса: на человека с руками, ногами и
/// лицом уходит десяток.
pub const MOST_PINS: usize = 32;

/// Одна булавка в точках клипа: пиксели проекта от его середины.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pin {
    /// Место на несогнутой картинке.
    pub rest: [f64; 2],
    /// Куда это место увели.
    pub place: [f64; 2],
    /// Насколько картинка вокруг булавки довёрнута.
    pub turn_degrees: f64,
    /// Во сколько раз она вокруг неё крупнее.
    pub size: f64,
}

impl Pin {
    pub const fn at(rest: [f64; 2]) -> Self {
        Self {
            rest,
            place: rest,
            turn_degrees: 0.0,
            size: 1.0,
        }
    }

    fn is_at_rest(&self) -> bool {
        *self == Self::at(self.rest)
    }
}

/// Все булавки клипа в один момент.
#[derive(Clone, Debug, PartialEq)]
pub struct Pinned {
    pub pins: Vec<Pin>,
    /// Насколько резко слабеет влияние булавки с расстоянием: чем больше, тем твёрже куски между
    /// сгибами. Обычно от 1 до 3.
    pub falloff: f64,
    /// Клеток сетки на длинную сторону картинки.
    pub mesh: u32,
}

impl Pinned {
    /// Гнуть нечего: картинка ложится как обычно.
    pub(crate) fn is_at_rest(&self) -> bool {
        self.pins.iter().all(Pin::is_at_rest)
    }
}

/// Отвечает, где булавки в конкретный момент проекта.
pub trait PinsSource: Send + Sync + std::fmt::Debug {
    fn pins_at(&self, at: MediaTime) -> Pinned;
}
