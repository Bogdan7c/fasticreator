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
    /// Где встаёт титр, брошенный на лицо и на предмет.
    pub title_on_face: DropPlace,
    pub title_on_object: DropPlace,
    /// Что делает эффект на лице, пока лица не видно.
    pub effect_on_hidden_face: HiddenFace,
    /// Мягкость края эффекта на лице, в процентах ширины лица. Ручки в окне нет: она есть у самой маски.
    pub face_feather: u8,
    /// Бросок ложится на поверхность, а с Shift едет за предметом. Обычно наоборот.
    pub prefers_surfaces: bool,
    /// Насколько сеть должна быть уверена, что это лицо, в процентах.
    pub face_confidence: u8,
    /// Не целиться броском в фон: стену, небо, зелень.
    pub skips_background: bool,
    /// Что занимает большую долю картинки, то фон, а не предмет. В процентах; ручки в окне нет.
    pub background_from: u8,
    /// Какой становится картинка, брошенная мимо цели, в процентах кадра. Ручки в окне нет.
    pub dropped_picture: u8,
    /// Просвет между целью и титром, в процентах высоты титра. Ручки в окне нет: титр и так двигают мышью.
    pub title_gap: u8,
    /// Во сколько раз клип, брошенный на лицо, больше самого лица, в процентах. Ручки в окне нет.
    pub face_cover: u8,
}

/// Что делает эффект, брошенный на лицо, пока лица не видно.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HiddenFace {
    /// Плыть дальше по догадке: спрятанное лицо не покажется, даже если трекер на миг его потеряет.
    Keep,
    /// Ждать, где лицо видели последний раз.
    Wait,
    /// Исчезнуть вместе с лицом.
    Fade,
}

/// Где встаёт титр, брошенный на картинку.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum DropPlace {
    /// Там, где его отпустили.
    Dropped,
    Above,
    Below,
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
    /// Кого ещё считать лицом, от нуля до единицы. Совсем без порога лицом стал бы каждый узор.
    pub fn least_sure_face(&self) -> f32 {
        f32::from(self.face_confidence.clamp(30, 99)) / 100.0
    }

    /// Фон ли это. `area` — доля картинки, `sides` — левый, верхний, правый и нижний край в её долях.
    pub fn is_background(&self, area: f64, sides: [f32; 4]) -> bool {
        /// Так близко к краю картинки очертания уже считаются доходящими до него: сеть недотягивает на клетку-другую.
        const NEAR_EDGE: f32 = 0.015;
        let [left, top, right, bottom] = sides;
        let low = [left, top].map(|side| side <= NEAR_EDGE);
        let high = [right, bottom].map(|side| side >= 1.0 - NEAR_EDGE);
        let touched = low.into_iter().chain(high).filter(|it| *it).count();
        // Человек крупным планом тоже доходит до низа и до обоих боков, а до верха вместе с ними — только фон.
        let surrounds = low[1] && touched >= 3;
        let is_huge = area > f64::from(self.background_from.clamp(5, 100)) / 100.0;
        self.skips_background && (is_huge || surrounds)
    }

    /// Мягкость края эффекта в долях ширины лица.
    pub fn feather(&self) -> f32 {
        f32::from(self.face_feather.min(100)) / 100.0
    }

    /// Просвет до титра в долях его высоты.
    pub fn gap(&self) -> f32 {
        f32::from(self.title_gap.min(200)) / 100.0
    }

    /// Во сколько раз клип больше лица, которое закрывает.
    pub fn cover(&self) -> f32 {
        f32::from(self.face_cover.max(50)) / 100.0
    }

    /// Во сколько раз уменьшить картинку, брошенную мимо цели.
    pub fn dropped_size(&self) -> f32 {
        f32::from(self.dropped_picture.clamp(5, 100)) / 100.0
    }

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
            title_on_face: DropPlace::Above,
            title_on_object: DropPlace::Dropped,
            effect_on_hidden_face: HiddenFace::Keep,
            face_feather: 10,
            prefers_surfaces: false,
            face_confidence: 70,
            skips_background: true,
            background_from: 60,
            dropped_picture: 35,
            title_gap: 25,
            face_cover: 135,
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
    fn walls_are_background_and_people_are_not() {
        let settings = TrackingSettings::default();
        // Стена слева от человека: сверху донизу и до левого края, но это лишь треть картинки.
        assert!(settings.is_background(0.33, [0.004, 0.004, 0.5, 0.996]));
        assert!(settings.is_background(0.7, [0.1, 0.1, 0.9, 0.9]));
        let close_up = [0.0, 0.2, 1.0, 1.0];
        assert!(!settings.is_background(0.5, close_up));
        assert!(
            !settings.is_background(0.2, [0.0, 0.0, 0.3, 0.8]),
            "вещь в углу"
        );
        let everything = TrackingSettings {
            skips_background: false,
            ..settings
        };
        assert!(!everything.is_background(0.9, [0.0, 0.0, 1.0, 1.0]));
    }

    #[test]
    fn silly_numbers_are_limited() {
        let text =
            "face_confidence = 0\nbackground_from = 0\ndropped_picture = 250\nface_cover = 0";
        let settings: TrackingSettings = toml::from_str(text).unwrap();
        assert!(settings.least_sure_face() >= 0.3);
        let small = [0.4, 0.4, 0.5, 0.5];
        assert!(
            !settings.is_background(0.01, small),
            "мелочь остаётся предметом"
        );
        assert!((settings.dropped_size() - 1.0).abs() < 1e-6);
        assert!(settings.cover() >= 0.5);
    }

    #[test]
    fn settings_survive_the_file() {
        let settings = TrackingSettings {
            network: NetworkUse::WhenInDoubt,
            every_frames: 9,
            model: Some("edgetam".into()),
            surfaces: Some("moge-2-vits-normal".into()),
            title_on_face: DropPlace::Below,
            effect_on_hidden_face: HiddenFace::Wait,
            prefers_surfaces: true,
            face_confidence: 80,
            ..TrackingSettings::default()
        };
        let text = toml::to_string(&settings).unwrap();
        assert_eq!(toml::from_str::<TrackingSettings>(&text).unwrap(), settings);
    }
}
