//! Сведение: что происходит со звуком дорожки целиком и с общим звуком монтажа.

use super::{AudioEffect, Effects, GainCurve};

/// Звуковая дорожка. Клипы и слои связаны с ней высотой: так же, как между собой.
#[derive(Clone, Debug)]
pub struct AudioTrack {
    /// Устойчивый номер: под ним возвращаются показания индикатора.
    pub id: u64,
    pub height: usize,
    /// Множитель громкости.
    pub gain: f32,
    pub balance: Balance,
    /// Эффекты на всю дорожку. Идут до громкости: компрессор не зависит от ползунка.
    pub effects: Effects<AudioEffect>,
    /// Громкость сверх `gain` во времени монтажа: здесь музыка уступает речи.
    pub automation: GainCurve,
}

/// Сдвиг звука между левым и правым каналами: −1 — только левый, 1 — только правый.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Balance(f32);

impl Balance {
    pub const CENTER: Self = Self(0.0);

    /// Число за пределами прижимается к краю, а не число значит середину.
    pub fn new(position: f32) -> Self {
        if position.is_finite() {
            Self(position.clamp(-1.0, 1.0))
        } else {
            Self::CENTER
        }
    }

    /// Множители левого и правого каналов. Посередине оба равны единице: дорожка, которую
    /// не трогали, звучит ровно как раньше.
    pub fn gains(self) -> [f32; 2] {
        [(1.0 - self.0).min(1.0), (1.0 + self.0).min(1.0)]
    }
}

/// Общий выход монтажа. У вложенного монтажа он не действует: выход у проекта один.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasterOutput {
    /// Множитель громкости.
    pub gain: f32,
    /// Выше этого уровня лимитер звук не пускает; 1 — предел цифрового звука.
    pub ceiling: f32,
}

impl Default for MasterOutput {
    fn default() -> Self {
        Self {
            gain: 1.0,
            ceiling: 1.0,
        }
    }
}
