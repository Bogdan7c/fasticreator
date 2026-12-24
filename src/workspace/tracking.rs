//! Как искать предметы: раздел `[tracking]` файла настроек.
use media_engine::tracking::LookPace;
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrackingSettings {
    /// Когда звать нейросеть.
    pub network: NetworkUse,
    /// На каждом каком кадре она смотрит, если `network = "regular"`.
    pub every_frames: u32,
    /// Имя модели. Без ключа — первая из каталога.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Имя сети, которая видит поверхности. Без ключа — первая из каталога: на её результате можно зарабатывать.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surfaces: Option<String>,
}

/// Когда нейросеть помогает обычному трекеру. Чем чаще, тем дольше ждать.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkUse {
    EveryFrame,
    /// Раз в несколько кадров и всегда, когда трекер сомневается.
    Regular,
    /// Только когда трекер сомневается.
    WhenInDoubt,
    Off,
}

impl TrackingSettings {
    /// `None` — нейросеть выключена.
    pub fn pace(&self) -> Option<LookPace> {
        match self.network {
            NetworkUse::EveryFrame => Some(LookPace::Every(NonZeroU32::MIN)),
            // Ноль из файла значит то же, что единица: чаще каждого кадра не посмотреть.
            NetworkUse::Regular => {
                let step = NonZeroU32::new(self.every_frames).unwrap_or(NonZeroU32::MIN);
                Some(LookPace::Every(step))
            }
            NetworkUse::WhenInDoubt => Some(LookPace::WhenInDoubt),
            NetworkUse::Off => None,
        }
    }
}

impl Default for TrackingSettings {
    fn default() -> Self {
        Self {
            network: NetworkUse::Regular,
            every_frames: 5,
            model: None,
            surfaces: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pace(text: &str) -> Option<LookPace> {
        toml::from_str::<TrackingSettings>(text).unwrap().pace()
    }

    #[test]
    fn the_file_says_how_often_to_look() {
        let every = |step| Some(LookPace::Every(NonZeroU32::new(step).unwrap()));
        assert_eq!(pace(""), every(5));
        assert_eq!(pace("every_frames = 12"), every(12));
        assert_eq!(pace("every_frames = 0"), every(1));
        assert_eq!(pace("network = \"every-frame\""), every(1));
        assert_eq!(
            pace("network = \"when-in-doubt\""),
            Some(LookPace::WhenInDoubt)
        );
        assert_eq!(pace("network = \"off\""), None);
        // Опечатка не теряется молча.
        assert!(toml::from_str::<TrackingSettings>("netwrok = \"off\"").is_err());
    }

    #[test]
    fn settings_survive_the_file() {
        let settings = TrackingSettings {
            network: NetworkUse::WhenInDoubt,
            every_frames: 9,
            model: Some("edgetam".into()),
            surfaces: Some("moge-2-vits-normal".into()),
        };
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<TrackingSettings>(&text).unwrap(), settings);
    }
}
