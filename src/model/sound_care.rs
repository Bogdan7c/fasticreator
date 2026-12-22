//! Что автоматика знает о звуке и что ей разрешено: чем занята дорожка, насколько музыка
//! уступает речи и насколько ровным сделать голос.
//!
//! Здесь только настройки. Сами кривые громкости считаются на ходу и в документ не попадают,
//! поэтому после любой перестановки клипов они снова верны.

/// Под какую громкость готовят ролик: у площадок для показа она своя.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LoudnessTarget {
    /// Видео в сети и социальные сети.
    WebVideo,
    Podcast,
    /// Эфирное телевидение, стандарт R128.
    Broadcast,
}

impl LoudnessTarget {
    pub const ALL: [Self; 3] = [Self::WebVideo, Self::Podcast, Self::Broadcast];

    pub const fn lufs(self) -> f64 {
        match self {
            Self::WebVideo => -14.0,
            Self::Podcast => -16.0,
            Self::Broadcast => -23.0,
        }
    }
}

/// Чем занята звуковая дорожка.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundRole {
    Voice,
    Music,
    Effects,
}

impl SoundRole {
    pub const ALL: [Self; 3] = [Self::Voice, Self::Music, Self::Effects];
}

/// Кто решил, чем занята дорожка.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum RoleChoice {
    /// Программа догадывается сама и передумает, если клипы сменятся.
    #[default]
    Guessed,
    Chosen(SoundRole),
}

/// На сколько децибел дорожка убавляется, пока говорят.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ducking(u8);

impl Ducking {
    pub const OFF: Self = Self(0);
    /// С такой глубиной приглушение включают: музыка слышна, но словам не мешает.
    pub const USUAL: Self = Self(12);
    pub const DEEPEST: Self = Self(40);

    pub fn from_db(db: f64) -> Self {
        // Не число при переводе в целое становится нулём: приглушения нет.
        Self(db.round().clamp(0.0, f64::from(Self::DEEPEST.0)) as u8)
    }

    pub fn db(self) -> f64 {
        f64::from(self.0)
    }

    pub fn is_on(self) -> bool {
        self != Self::OFF
    }
}

/// Забота о голосе клипа.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct VoiceCare {
    evenness: u8,
}

impl VoiceCare {
    /// Полное выравнивание: каждая фраза звучит с одной громкостью.
    pub const EVEN: Self = Self { evenness: 100 };

    /// Насколько ровной делать громкость, в процентах; 0 — голос не тронут.
    pub fn with_evenness(self, percent: f32) -> Self {
        Self {
            evenness: percent.round().clamp(0.0, 100.0) as u8,
        }
    }

    pub fn evenness(self) -> f32 {
        f32::from(self.evenness)
    }

    pub fn is_even_needed(self) -> bool {
        self.evenness > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_stay_inside_their_scales() {
        assert_eq!(Ducking::from_db(f64::NAN), Ducking::OFF);
        assert_eq!(Ducking::from_db(-3.0), Ducking::OFF);
        assert_eq!(Ducking::from_db(500.0), Ducking::DEEPEST);
        let care = VoiceCare::default();
        assert_eq!(care.with_evenness(250.0), VoiceCare::EVEN);
        assert_eq!(care.with_evenness(f32::NAN), care);
        assert!(!care.is_even_needed() && VoiceCare::EVEN.is_even_needed());
    }
}
