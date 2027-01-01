//! Файлы библиотеки: как их описывают и что про них помнит проект.
use super::{
    Around, Wire,
    amounts::Ratio,
    effects::{profile_keys, profile_of},
    field, is_default,
    text::Color,
    time::{Length, SourceMoment},
};
use crate::{fault::Fault, reasons, refusals::fault_of_model};
use document::file_stamp::ContentMark as ModelMark;
use document::model::{
    media::{FileContent as ModelContent, MediaSourceSpec, MediaStreams},
    settings::{FrameRate as ModelRate, FrameSize as ModelSize},
    source_color::SourceColor as ModelColor,
    speech_fixes::SpeechFix as ModelFix,
};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;

/// Размер кадра в пикселях.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["settings.frame_size_zero"]))]
pub struct FrameSize {
    #[schemars(range(min = 1), extend("x-unit" = "pixels"))]
    pub width: u32,
    #[schemars(range(min = 1), extend("x-unit" = "pixels"))]
    pub height: u32,
}

impl Wire for FrameSize {
    type Model = ModelSize;

    fn read(self, _: &Around<'_>) -> Result<ModelSize, Fault> {
        ModelSize::new(self.width, self.height).map_err(fault_of_model)
    }

    fn write(model: &ModelSize) -> Self {
        Self {
            width: model.width(),
            height: model.height(),
        }
    }
}

/// Кадров в секунду, точно: «25» или «30000/1001».
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FrameRate(pub Ratio);

impl Wire for FrameRate {
    type Model = ModelRate;

    fn read(self, _: &Around<'_>) -> Result<ModelRate, Fault> {
        let broken = || Fault::unreadable("frame_rate");
        let ratio = self.0.parse().ok_or_else(broken)?;
        let part = |number: u64| u32::try_from(number).map_err(|_| broken());
        ModelRate::new(part(ratio.numerator())?, part(ratio.denominator())?).map_err(fault_of_model)
    }

    fn write(model: &ModelRate) -> Self {
        Self(Ratio::of(model.ratio()))
    }
}

impl JsonSchema for FrameRate {
    fn schema_name() -> Cow<'static, str> {
        "FrameRate".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({
            "description": "Кадров в секунду, точно: «25» или «30000/1001».",
            "type": "string",
            "pattern": r"^[0-9]+(\.[0-9]+)?(/[0-9]+)?$",
            "x-unit": "frames_per_second",
            "x-refusals": [reasons::FRAME_RATE_ZERO],
        })
    }
}

/// Профиль цвета файла: «as_recorded» — верить отметкам самого файла, иначе имя профиля.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct SourceColor(pub String);

const AS_RECORDED: &str = "as_recorded";

impl Default for SourceColor {
    fn default() -> Self {
        Self(AS_RECORDED.to_owned())
    }
}

impl Wire for SourceColor {
    type Model = ModelColor;

    fn read(self, _: &Around<'_>) -> Result<ModelColor, Fault> {
        if self.0 == AS_RECORDED {
            return Ok(ModelColor::AsRecorded);
        }
        profile_of(&self.0).map(ModelColor::Profile)
    }

    fn write(model: &ModelColor) -> Self {
        match model {
            ModelColor::AsRecorded => Self::default(),
            ModelColor::Profile(profile) => Self(profile.key().to_owned()),
        }
    }
}

impl JsonSchema for SourceColor {
    fn schema_name() -> Cow<'static, str> {
        "SourceColor".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let mut names = vec![AS_RECORDED];
        names.extend(profile_keys());
        json_schema!({
            "description": "Профиль цвета файла: верить его отметкам или считать снятым в этом профиле.",
            "type": "string", "enum": names, "default": AS_RECORDED,
        })
    }
}

/// Файл, который уже разобрали: команда верит этому описанию и сам файл не открывает.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MediaFile {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(extend("x-rights" = ["read_files"]))]
    pub path: Option<String>,
    /// Есть ли в файле картинка.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub has_video: bool,
    /// Есть ли в файле звук.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub has_audio: bool,
    pub duration: Length,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_size: Option<FrameSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<FrameRate>,
    /// Неподвижная картинка: длиной файла её клипы не ограничены.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub is_still: bool,
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub color: SourceColor,
    /// Примета содержимого. Не названа — её снимет сам редактор.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<ContentMark>,
}

impl Wire for MediaFile {
    type Model = MediaSourceSpec;

    fn read(self, around: &Around<'_>) -> Result<MediaSourceSpec, Fault> {
        let streams = MediaStreams {
            video: self.has_video,
            audio: self.has_audio,
        };
        let duration = field!(around, self.duration, "duration");
        let mut spec = MediaSourceSpec::new(&self.name, streams, duration)
            .with_color(field!(around, self.color, "color"))
            .with_mark(field!(around, self.content, "content"));
        if let Some(path) = &self.path {
            spec = spec.with_path(path);
        }
        if let Some(size) = field!(around, self.frame_size, "frame_size") {
            spec = spec.with_video_frame_size(size);
        }
        if let Some(rate) = field!(around, self.frame_rate, "frame_rate") {
            spec = spec.with_frame_rate(rate);
        }
        Ok(if self.is_still {
            spec.into_still_image()
        } else {
            spec
        })
    }

    fn write(model: &MediaSourceSpec) -> Self {
        Self {
            name: model.name().to_owned(),
            path: model.asset_path().map(str::to_owned),
            has_video: model.streams().video,
            has_audio: model.streams().audio,
            duration: Wire::write(&model.duration()),
            frame_size: Wire::write(&model.frame_size()),
            frame_rate: Wire::write(&model.frame_rate()),
            is_still: model.is_still(),
            color: SourceColor::write(&model.color()),
            content: Wire::write(&model.mark()),
        }
    }
}

/// Что нашли в файле, который переписали под прежним именем. Команда верит этому описанию и сам файл не открывает.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FileContent {
    /// Есть ли в файле картинка.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub has_video: bool,
    /// Есть ли в файле звук.
    #[serde(default, skip_serializing_if = "is_default")]
    #[schemars(skip_serializing_if = "crate::wire::always_named")]
    pub has_audio: bool,
    pub duration: Length,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_size: Option<FrameSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_rate: Option<FrameRate>,
    /// Примета содержимого. Не названа — её снимет сам редактор.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<ContentMark>,
}

/// Примета содержимого файла: размер в байтах, дефис и 32 шестнадцатеричных знака. У переехавшего файла она та же, у другого под прежним именем — другая.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct ContentMark(#[schemars(regex(pattern = "^[0-9]+-[0-9a-f]{32}$"))] String);

impl Wire for ContentMark {
    type Model = ModelMark;

    fn read(self, _: &Around<'_>) -> Result<ModelMark, Fault> {
        let wrong = |_| Fault::new(reasons::VALUE_OUT_OF_RANGE);
        self.0.parse().map_err(wrong)
    }

    fn write(model: &ModelMark) -> Self {
        Self(model.to_string())
    }
}

impl Wire for FileContent {
    type Model = ModelContent;

    fn read(self, around: &Around<'_>) -> Result<ModelContent, Fault> {
        let streams = MediaStreams {
            video: self.has_video,
            audio: self.has_audio,
        };
        let duration = field!(around, self.duration, "duration");
        let mut content = ModelContent::new(streams, duration).map_err(fault_of_model)?;
        if let Some(size) = field!(around, self.frame_size, "frame_size") {
            content = content.with_frame_size(size).map_err(fault_of_model)?;
        }
        if let Some(rate) = field!(around, self.frame_rate, "frame_rate") {
            content = content.with_frame_rate(rate);
        }
        Ok(content.with_mark(field!(around, self.content, "content")))
    }

    fn write(model: &ModelContent) -> Self {
        Self {
            has_video: model.streams().video,
            has_audio: model.streams().audio,
            duration: Wire::write(&model.duration()),
            frame_size: Wire::write(&model.frame_size()),
            frame_rate: Wire::write(&model.frame_rate()),
            content: Wire::write(&model.mark()),
        }
    }
}

/// Отрезок файла и то, что в нём на самом деле сказано.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(extend("x-refusals" = ["speech.fix_empty"]))]
pub struct SpeechFix {
    pub start: SourceMoment,
    pub end: SourceMoment,
    #[schemars(extend("x-content" = true))]
    pub text: String,
}

impl Wire for SpeechFix {
    type Model = ModelFix;

    fn read(self, around: &Around<'_>) -> Result<ModelFix, Fault> {
        let start = field!(around, self.start, "start");
        let end = field!(around, self.end, "end");
        let empty = || Fault::new(reasons::SPEECH_FIX_EMPTY);
        ModelFix::new(start, end, &self.text).ok_or_else(empty)
    }

    fn write(model: &ModelFix) -> Self {
        Self {
            start: Wire::write(&model.start()),
            end: Wire::write(&model.end()),
            text: model.text().to_owned(),
        }
    }
}

/// Цвет без непрозрачности: «#ff8000».
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Shade(pub Color);

impl Wire for Shade {
    type Model = document::model::repaint::Shade;

    fn read(self, _: &Around<'_>) -> Result<Self::Model, Fault> {
        let [red, green, blue, _] = self.0.read_channels()?;
        Ok(document::model::repaint::Shade([red, green, blue]))
    }

    fn write(model: &Self::Model) -> Self {
        let [red, green, blue] = model.0;
        Self(Color::of([red, green, blue, u8::MAX]))
    }
}
