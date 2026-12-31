//! Как искать предметы: раздел `[tracking]` файла настроек.
use crate::{preferences::described::described, session::services::objects::networks::Searching};
use media_engine::tracking::LookPace;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU32, ops::RangeInclusive};

described! {
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(default, deny_unknown_fields)]
    pub struct TrackingSettings {
        /// Когда звать нейросеть.
        #[setting(choice().on(SettingsPage::Tracking))]
        pub network: NetworkUse,
        /// На каждом каком кадре она смотрит, если `network = "regular"`.
        #[setting(choice().within(Self::EVERY_FRAMES).on(SettingsPage::Tracking))]
        pub every_frames: u32,
        /// Имя модели. Без ключа — первая из каталога.
        #[setting(owner_only(Why::NeedsWarning).on(SettingsPage::Tracking))]
        pub model: Option<String>,
        /// Имя сети, которая видит поверхности. Без ключа — первая из каталога: на её результате можно зарабатывать.
        #[setting(owner_only(Why::NeedsWarning).on(SettingsPage::Tracking))]
        pub surfaces: Option<String>,
        /// Где встаёт титр, брошенный на лицо.
        #[setting(choice().on(SettingsPage::Tracking))]
        pub title_on_face: DropPlace,
        /// Где встаёт титр, брошенный на предмет.
        #[setting(choice().on(SettingsPage::Tracking))]
        pub title_on_object: DropPlace,
        /// Что делает эффект на лице, пока лица не видно.
        #[setting(choice().on(SettingsPage::Tracking))]
        pub effect_on_hidden_face: HiddenFace,
        /// Мягкость края эффекта на лице, в процентах ширины лица. Ручки в окне нет: она есть у самой маски.
        #[setting(choice().within(Self::FEATHERS))]
        pub face_feather: u8,
        /// Бросок ложится на поверхность, а с Shift едет за предметом. Обычно наоборот.
        #[setting(choice().on(SettingsPage::Tracking))]
        pub prefers_surfaces: bool,
        /// Насколько сеть должна быть уверена, что это лицо, в процентах.
        #[setting(choice().within(Self::CONFIDENCES).on(SettingsPage::Tracking))]
        pub face_confidence: u8,
        /// Не целиться броском в фон: стену, небо, зелень.
        #[setting(choice().on(SettingsPage::Tracking))]
        pub skips_background: bool,
        /// Что занимает большую долю картинки, то фон, а не предмет. В процентах; ручки в окне нет.
        #[setting(choice().within(Self::BACKGROUNDS))]
        pub background_from: u8,
        /// Какой становится картинка, брошенная мимо цели, в процентах кадра. Ручки в окне нет.
        #[setting(choice().within(Self::DROPPED_SIZES))]
        pub dropped_picture: u8,
        /// Просвет между целью и титром, в процентах высоты титра. Ручки в окне нет: титр и так двигают мышью.
        #[setting(choice().within(Self::GAPS))]
        pub title_gap: u8,
        /// Во сколько раз клип, брошенный на лицо, больше самого лица, в процентах. Ручки в окне нет.
        #[setting(choice().within(Self::COVERS))]
        pub face_cover: u8,
    }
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

/// Число за краем из файла встаёт на край. Проценты отдают долей.
fn share(percent: u8, limits: &RangeInclusive<u8>) -> f32 {
    f32::from(percent.clamp(*limits.start(), *limits.end())) / 100.0
}

impl TrackingSettings {
    /// Совсем без порога лицом стал бы каждый узор.
    const CONFIDENCES: RangeInclusive<u8> = 30..=99;
    const BACKGROUNDS: RangeInclusive<u8> = 5..=100;
    const FEATHERS: RangeInclusive<u8> = 0..=100;
    const GAPS: RangeInclusive<u8> = 0..=200;
    const COVERS: RangeInclusive<u8> = 50..=u8::MAX;
    const DROPPED_SIZES: RangeInclusive<u8> = 5..=100;
    /// Реже одного раза в секунду сеть уже ничего не спасает.
    pub const EVERY_FRAMES: RangeInclusive<u32> = 1..=30;

    /// Кого ещё считать лицом, от нуля до единицы.
    pub fn least_sure_face(&self) -> f32 {
        share(self.face_confidence, &Self::CONFIDENCES)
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
        let is_huge = area > f64::from(share(self.background_from, &Self::BACKGROUNDS));
        self.skips_background && (is_huge || surrounds)
    }

    /// Мягкость края эффекта в долях ширины лица.
    pub fn feather(&self) -> f32 {
        share(self.face_feather, &Self::FEATHERS)
    }

    /// Просвет до титра в долях его высоты.
    pub fn gap(&self) -> f32 {
        share(self.title_gap, &Self::GAPS)
    }

    /// Во сколько раз клип больше лица, которое закрывает.
    pub fn cover(&self) -> f32 {
        share(self.face_cover, &Self::COVERS)
    }

    /// Во сколько раз уменьшить картинку, брошенную мимо цели.
    pub fn dropped_size(&self) -> f32 {
        share(self.dropped_picture, &Self::DROPPED_SIZES)
    }

    /// Как искать предметы: это нужно службам.
    pub(crate) fn searching(&self) -> Searching {
        Searching {
            network: self.model.clone(),
            pace: self.pace(),
        }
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
