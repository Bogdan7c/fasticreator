//! Сведение звука: громкость в децибелах и баланс каналов.
//!
//! Значения целые, как и время: два одинаковых положения ползунка всегда равны друг другу.

use super::inherit::inherits;
use super::sound_care::{Ducking, RoleChoice};
use super::wanted::Wanted;

/// Сколько делений в одном децибеле.
const STEPS_PER_DB: f64 = 100.0;

/// Громкость дорожки или общего выхода. На нижнем краю звука нет совсем.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Volume(i16);

impl Volume {
    /// Звук не меняется.
    pub const UNITY: Self = Self(0);
    pub const SILENT: Self = Self(-60_00);
    pub const LOUDEST: Self = Self(12_00);

    /// Число за краями шкалы прижимается к ним; не число оставляет звук как есть.
    pub fn from_db(db: f64) -> Self {
        if db.is_nan() {
            return Self::UNITY;
        }
        let steps = (db * STEPS_PER_DB).round();
        let (quietest, loudest) = (f64::from(Self::SILENT.0), f64::from(Self::LOUDEST.0));
        Self(steps.clamp(quietest, loudest) as i16)
    }

    pub fn db(self) -> f64 {
        f64::from(self.0) / STEPS_PER_DB
    }

    pub fn is_silent(self) -> bool {
        self == Self::SILENT
    }

    /// Во сколько раз меняется размах волны.
    pub fn gain(self) -> f32 {
        if self.is_silent() {
            0.0
        } else {
            10f64.powf(self.db() / 20.0) as f32
        }
    }

    /// Громкость по размаху волны в процентах: столько хранит вид клипа.
    pub fn from_percent(percent: f32) -> Self {
        if percent > 0.0 {
            Self::from_db(20.0 * (f64::from(percent) / 100.0).log10())
        } else if percent.is_nan() {
            Self::UNITY
        } else {
            Self::SILENT
        }
    }

    pub fn percent(self) -> f32 {
        self.gain() * 100.0
    }

    /// Громкость, у которой размах волны меняется в `gain` раз.
    fn from_gain(gain: f64) -> Self {
        if gain > 0.0 {
            Self::from_db(20.0 * gain.log10())
        } else {
            Self::SILENT
        }
    }
}

impl Default for Volume {
    fn default() -> Self {
        Self::UNITY
    }
}

/// Сдвиг между каналами в процентах: −100 — только левый, 100 — только правый.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Balance(i8);

impl Balance {
    pub const CENTER: Self = Self(0);

    pub fn from_percent(percent: f64) -> Self {
        // Не число при переводе в целое становится нулём, то есть серединой.
        Self(percent.round().clamp(-100.0, 100.0) as i8)
    }

    pub const fn percent(self) -> i8 {
        self.0
    }

    /// Множители левого и правого каналов: сдвиг убавляет дальний канал, ближний не трогает.
    fn gains(self) -> [f64; 2] {
        let position = f64::from(self.0) / 100.0;
        [(1.0 - position).min(1.0), (1.0 + position).min(1.0)]
    }

    /// Сдвиг, при котором каналы относятся друг к другу так же. Обоих нет — сдвигать нечего.
    fn from_gains([left, right]: [f64; 2]) -> Self {
        let louder = left.max(right);
        if louder <= 0.0 {
            return Self::CENTER;
        }
        Self::from_percent((right - left) / louder * 100.0)
    }
}

/// Как дорожка входит в общий звук.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrackMix {
    pub volume: Volume,
    pub balance: Balance,
    /// Слышны только дорожки с этой отметкой, если она есть хоть у одной.
    pub solo: bool,
    pub role: RoleChoice,
    /// Насколько дорожка уступает речи.
    pub ducking: Ducking,
}

inherits!(TrackMix { volume, balance, solo, role, ducking; });

impl TrackMix {
    /// Поля, которые стали другими. Каждое крутят отдельно, поэтому и названы они порознь.
    pub(crate) fn fields_since(&self, before: &Self) -> impl Iterator<Item = &'static str> + use<> {
        // Перечислены все поля: забытое новое поле не соберётся.
        let Self {
            volume,
            balance,
            solo,
            role,
            ducking,
        } = self;
        let fields = [
            (*volume != before.volume, "mix.volume"),
            (*balance != before.balance, "mix.balance"),
            (*solo != before.solo, "mix.solo"),
            (*role != before.role, "mix.role"),
            (*ducking != before.ducking, "mix.ducking"),
        ];
        let changed = fields.into_iter().filter(|(is_other, _)| *is_other);
        changed.map(|(_, field)| field)
    }

    /// Берёт у `now` выбранное: каждую ручку отдельно.
    pub(crate) fn take(&mut self, now: &Self, wanted: Wanted<'_>) {
        let Self {
            volume,
            balance,
            solo,
            role,
            ducking,
        } = self;
        wanted.put("mix.volume", volume, &now.volume);
        wanted.put("mix.balance", balance, &now.balance);
        wanted.put("mix.solo", solo, &now.solo);
        wanted.put("mix.role", role, &now.role);
        wanted.put("mix.ducking", ducking, &now.ducking);
    }

    /// Дорожка, чей звук идёт дальше через дорожку `outer`: каналы умножаются по отдельности,
    /// поэтому сдвиги нельзя просто сложить. Громкость прижимается к краю шкалы.
    pub fn through(self, outer: Self) -> Self {
        let (inner_sides, outer_sides) = (self.balance.gains(), outer.balance.gains());
        let sides = [0, 1].map(|side| inner_sides[side] * outer_sides[side]);
        Self {
            volume: Volume::from_gain(self.gain_through(outer) * sides[0].max(sides[1])),
            balance: Balance::from_gains(sides),
            solo: outer.solo,
            // Выбранное рукой не теряется: догадка уступает выбору на внешней дорожке.
            role: match self.role {
                RoleChoice::Guessed => outer.role,
                chosen @ RoleChoice::Chosen(_) => chosen,
            },
            // Обе дорожки уступают одной и той же речи: слышно более глубокое приглушение.
            ducking: self.ducking.max(outer.ducking),
        }
    }

    /// Вместе с дорожкой `outer` выходит громче, чем умеет шкала одной дорожки.
    pub fn is_too_loud_through(self, outer: Self) -> bool {
        // Полделения шкалы: округление самой громкости превышением не считается.
        let rounding = 0.5 / STEPS_PER_DB;
        20.0 * self.gain_through(outer).log10() > Volume::LOUDEST.db() + rounding
    }

    fn gain_through(self, outer: Self) -> f64 {
        if self.volume.is_silent() || outer.volume.is_silent() {
            return 0.0;
        }
        10f64.powf((self.volume.db() + outer.volume.db()) / 20.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decibels_turn_into_amplitude() {
        assert_eq!(Volume::UNITY.gain(), 1.0);
        assert!((Volume::from_db(-6.02).gain() - 0.5).abs() < 1e-3);
        assert_eq!(Volume::from_db(-90.0).gain(), 0.0);
        assert_eq!(Volume::from_db(f64::INFINITY), Volume::LOUDEST);
        assert_eq!(Volume::from_db(f64::NAN), Volume::UNITY);
        assert_eq!(Balance::from_percent(f64::NAN), Balance::CENTER);
    }

    #[test]
    fn a_track_inside_a_track_adds_up() {
        let mix = |db, percent| TrackMix {
            volume: Volume::from_db(db),
            balance: Balance::from_percent(percent),
            ..TrackMix::default()
        };
        assert_eq!(mix(-6.0, 0.0).through(mix(-3.0, 0.0)), mix(-9.0, 0.0));
        assert_eq!(mix(-60.0, 0.0).through(mix(12.0, 0.0)), mix(-60.0, 0.0));
        // Левый канал убавлен дважды вдвое, правый не тронут.
        assert_eq!(mix(0.0, 50.0).through(mix(0.0, 50.0)), mix(0.0, 75.0));
        // Встречные сдвиги убавляют каждый свой канал: звук посередине, но тише.
        assert_eq!(mix(0.0, -50.0).through(mix(0.0, 50.0)), mix(-6.02, 0.0));
        assert_eq!(mix(0.0, -100.0).through(mix(0.0, 100.0)), mix(-60.0, 0.0));
        let (loud, louder) = (mix(6.0, 0.0), mix(6.1, 0.0));
        assert!(!loud.is_too_loud_through(loud) && loud.is_too_loud_through(louder));
        assert!(!mix(-60.0, 0.0).is_too_loud_through(mix(12.0, 0.0)));
    }
}
