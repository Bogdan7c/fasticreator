//! Настройки проекта, форматы кадра и состояние дорожки.
use super::{
    Around, Wire,
    amounts::{Decibels, Share},
    care::ShutterAngle,
    field,
    media::{FrameRate, FrameSize},
    mirror,
    text::Spot,
};
use crate::fault::Fault;
use document::model::{
    motion_blur::BlurSamples as ModelSamples,
    settings::SettingsEdit,
    sound_care::{Ducking as ModelDucking, RoleChoice},
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

mirror! {
    /// У каких клипов ключи появления и ухода держатся за края, когда меняется длина клипа.
    enum KeepEnds = document::model::settings::KeepEnds {
        /// У титров, фото, стоп-кадров и слоёв.
        Graphics,
        /// И у съёмки тоже.
        Everything,
        /// Ключи всегда остаются на своих кадрах.
        Nothing,
    }
}

/// Сколько самое большее мест клипа складывается в один смаз.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BlurSamples(pub u16);

impl Wire for BlurSamples {
    type Model = ModelSamples;

    fn read(self, _: &Around<'_>) -> Result<ModelSamples, Fault> {
        Ok(ModelSamples::new(self.0))
    }

    fn write(model: &ModelSamples) -> Self {
        Self(model.count())
    }
}

impl JsonSchema for BlurSamples {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "BlurSamples".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let limits = ModelSamples::LIMITS;
        json_schema!({
            "type": "integer", "minimum": 0,
            "x-minimum": limits.start(), "x-maximum": limits.end(),
        })
    }
}

/// Настройки проекта. Названо только то, что меняют.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_size: Option<FrameSize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<FrameRate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1), extend("x-unit" = "hertz"))]
    pub sample_rate: Option<u32>,
    /// Каналов звука.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1))]
    pub channels: Option<u16>,
    /// Общая громкость проекта.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master: Option<Decibels>,
    /// Потолок пиков.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<Decibels>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_ends: Option<KeepEnds>,
    /// Смазаны ли клипы, которые движутся по кадру.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blurs_motion: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shutter_angle: Option<ShutterAngle>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub blur_samples: Option<BlurSamples>,
}

impl Wire for Settings {
    type Model = Vec<SettingsEdit>;

    fn read(self, around: &Around<'_>) -> Result<Vec<SettingsEdit>, Fault> {
        let edits = [
            field!(around, self.frame_size, "frame_size").map(SettingsEdit::FrameSize),
            field!(around, self.frame_rate, "frame_rate").map(SettingsEdit::FrameRate),
            self.sample_rate.map(SettingsEdit::SampleRate),
            self.channels.map(SettingsEdit::Channels),
            self.master.read(around)?.map(SettingsEdit::Master),
            self.ceiling.read(around)?.map(SettingsEdit::Ceiling),
            self.keep_ends.read(around)?.map(SettingsEdit::KeepEnds),
            self.blurs_motion.map(SettingsEdit::BlursMotion),
            self.shutter_angle
                .read(around)?
                .map(SettingsEdit::ShutterAngle),
            self.blur_samples
                .read(around)?
                .map(SettingsEdit::BlurSamples),
        ];
        Ok(edits.into_iter().flatten().collect())
    }

    /// Из двух правок одной настройки действует последняя — она и останется.
    fn write(model: &Vec<SettingsEdit>) -> Self {
        let mut settings = Self::default();
        for edit in model {
            match edit {
                SettingsEdit::FrameSize(size) => settings.frame_size = Some(Wire::write(size)),
                SettingsEdit::FrameRate(rate) => settings.frame_rate = Some(Wire::write(rate)),
                SettingsEdit::SampleRate(rate) => settings.sample_rate = Some(*rate),
                SettingsEdit::Channels(channels) => settings.channels = Some(*channels),
                SettingsEdit::Master(volume) => settings.master = Some(Wire::write(volume)),
                SettingsEdit::Ceiling(volume) => settings.ceiling = Some(Wire::write(volume)),
                SettingsEdit::KeepEnds(ends) => settings.keep_ends = Some(Wire::write(ends)),
                SettingsEdit::BlursMotion(is_on) => settings.blurs_motion = Some(*is_on),
                SettingsEdit::ShutterAngle(angle) => {
                    settings.shutter_angle = Some(Wire::write(angle));
                }
                SettingsEdit::BlurSamples(samples) => {
                    settings.blur_samples = Some(Wire::write(samples));
                }
            }
        }
        settings
    }
}

mirror! {
    /// Место у краёв кадра, которое закроет сама площадка. Доли ширины и высоты кадра.
    struct SafeZone = document::model::project::SafeZone {
        #[schemars(extend("x-content" = true))]
        name: String,
        left: Share,
        top: Share,
        right: Share,
        bottom: Share,
    }
}

mirror! {
    /// Как клип встаёт в кадр другого формата.
    enum FrameFit = document::model::frame_place::Fit {
        /// Съёмка на весь кадр снова закрывает кадр, титр и плашка держатся за свой край.
        Auto,
        /// Закрывает кадр целиком, лишнее уходит за край.
        Fill,
        /// Видно целиком, по краям остаётся место.
        Whole,
        /// Держится за край, угол или середину свободного места.
        Hold(spot: Spot),
    }
}

mirror! {
    /// Что из места клипа в формате меняют отдельно.
    #[derive(Copy, Eq, PartialOrd, Ord)]
    enum PlacePart = document::model::frame_place::PlacePart {
        Position,
        Size,
        Rotation,
        Crop,
        /// Виден ли клип в этом формате.
        Shown,
        /// Сколько места у строк титра.
        Room,
    }
}

/// Чем занята звуковая дорожка.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackRole {
    /// Программа догадывается сама и передумает, если клипы сменятся.
    #[default]
    Guessed,
    Voice,
    Music,
    Effects,
}

impl Wire for TrackRole {
    type Model = RoleChoice;

    fn read(self, _: &Around<'_>) -> Result<RoleChoice, Fault> {
        use document::model::sound_care::SoundRole;
        Ok(match self {
            Self::Guessed => RoleChoice::Guessed,
            Self::Voice => RoleChoice::Chosen(SoundRole::Voice),
            Self::Music => RoleChoice::Chosen(SoundRole::Music),
            Self::Effects => RoleChoice::Chosen(SoundRole::Effects),
        })
    }

    fn write(model: &RoleChoice) -> Self {
        use document::model::sound_care::SoundRole;
        match model {
            RoleChoice::Guessed => Self::Guessed,
            RoleChoice::Chosen(SoundRole::Voice) => Self::Voice,
            RoleChoice::Chosen(SoundRole::Music) => Self::Music,
            RoleChoice::Chosen(SoundRole::Effects) => Self::Effects,
        }
    }
}

/// На сколько децибел дорожка убавляется, пока говорят. Ноль — не уступает.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Ducking(pub f64);

impl Wire for Ducking {
    type Model = ModelDucking;

    fn read(self, _: &Around<'_>) -> Result<ModelDucking, Fault> {
        Ok(ModelDucking::from_db(self.0))
    }

    fn write(model: &ModelDucking) -> Self {
        Self(model.db())
    }
}

impl JsonSchema for Ducking {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> Cow<'static, str> {
        "Ducking".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "type": "number", "x-unit": "decibels",
            "x-minimum": 0, "x-maximum": ModelDucking::DEEPEST.db(),
        })
    }
}
