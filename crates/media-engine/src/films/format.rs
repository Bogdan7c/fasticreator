//! Чем сжимать готовые кадры. Все форматы пишет и читает видеокарта.
//!
//! Замеры и доводы — в `docs/render-cache.md`.
use crate::{
    export::{
        Container, VideoCodec,
        video::{Bits, KeyFrames, LooksAhead, PictureCodec, ProResKind, VideoPlan},
    },
    ff::hardware::EncoderPicture,
    time::FrameRate,
    timeline::PixelSize,
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

/// Опорный кадр раз в полсекунды: место вдвое меньше, а прыжок ещё терпим.
const SPARSE_KEYS: KeyFrames = KeyFrames::EveryFrames(15);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FilmFormat {
    /// HEVC, каждый кадр сам по себе.
    #[default]
    Hevc,
    /// HEVC, где кадры опираются на соседние.
    HevcSparse,
    Av1,
    H264,
    ProResLight,
    ProRes,
    ProResHigh,
    Apv,
}

/// Насколько точно хранить картинку. У ProRes точность задаёт сам формат.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FilmQuality {
    Compact,
    /// На глаз не отличить от исходного.
    #[default]
    Balanced,
    High,
}

/// Как записать ролик.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FilmStyle {
    pub format: FilmFormat,
    pub quality: FilmQuality,
}

impl FilmFormat {
    /// В этом порядке их выбирает и автоматика: первый, с которым справилась видеокарта.
    pub const ALL: [Self; 8] = [
        Self::Hevc,
        Self::Av1,
        Self::HevcSparse,
        Self::H264,
        Self::Apv,
        Self::ProResLight,
        Self::ProRes,
        Self::ProResHigh,
    ];

    /// Имя для файлов: оно не меняется.
    pub const fn key(self) -> &'static str {
        match self {
            Self::Hevc => "hevc",
            Self::HevcSparse => "hevc-sparse",
            Self::Av1 => "av1",
            Self::H264 => "h264",
            Self::ProResLight => "prores-lt",
            Self::ProRes => "prores-422",
            Self::ProResHigh => "prores-hq",
            Self::Apv => "apv",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|format| format.key() == key)
    }

    /// Слушается ли формат ручки качества.
    pub const fn has_quality(self) -> bool {
        !matches!(self, Self::ProResLight | Self::ProRes | Self::ProResHigh)
    }

    /// Слушается ли формат битрейта и частоты опорных кадров.
    pub const fn takes_bit_rate(self) -> bool {
        matches!(self, Self::Hevc | Self::HevcSparse | Self::Av1 | Self::H264)
    }

    const fn codec(self) -> PictureCodec {
        match self {
            Self::Hevc | Self::HevcSparse => PictureCodec::Delivery(VideoCodec::Hevc),
            Self::Av1 => PictureCodec::Delivery(VideoCodec::Av1),
            Self::H264 => PictureCodec::Delivery(VideoCodec::H264),
            Self::ProResLight => PictureCodec::ProRes(ProResKind::Light),
            Self::ProRes => PictureCodec::ProRes(ProResKind::Standard),
            Self::ProResHigh => PictureCodec::ProRes(ProResKind::HighQuality),
            Self::Apv => PictureCodec::Apv,
        }
    }

    /// Меньше число — точнее. Шкала у каждого кодека своя.
    const fn bits(self, quality: FilmQuality) -> Bits {
        let [compact, balanced, high] = match self {
            Self::Hevc | Self::HevcSparse | Self::H264 => [26, 20, 16],
            // При этих числах разница с исходником та же, что у HEVC.
            Self::Av1 => [110, 57, 37],
            Self::Apv => [32, 22, 14],
            Self::ProResLight | Self::ProRes | Self::ProResHigh => return Bits::ByCodec,
        };
        Bits::Quality(match quality {
            FilmQuality::Compact => compact,
            FilmQuality::Balanced => balanced,
            FilmQuality::High => high,
        })
    }
}

/// В файлах формат живёт под своим именем: см. [`FilmFormat::key`].
impl Serialize for FilmFormat {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.key())
    }
}

impl<'de> Deserialize<'de> for FilmFormat {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let key = String::deserialize(deserializer)?;
        Self::from_key(&key).ok_or_else(|| D::Error::custom(format!("unknown video format {key}")))
    }
}

impl FilmStyle {
    pub(super) const fn plan(self, size: PixelSize, frame_rate: FrameRate) -> VideoPlan {
        VideoPlan {
            codec: self.format.codec(),
            // В MKV время округлено до миллисекунд, и номера кадров по нему не найти.
            container: match self.format {
                // В MOV эти кодеки не кладут.
                FilmFormat::Av1 | FilmFormat::Apv => Container::Mp4,
                _ => Container::Mov,
            },
            size,
            frame_rate,
            looks_ahead: LooksAhead::Never,
            picture: match self.format {
                FilmFormat::H264 => EncoderPicture::Eight,
                FilmFormat::Hevc | FilmFormat::HevcSparse | FilmFormat::Av1 => EncoderPicture::Ten,
                FilmFormat::Apv
                | FilmFormat::ProResLight
                | FilmFormat::ProRes
                | FilmFormat::ProResHigh => EncoderPicture::Wide,
            },
            bits: self.format.bits(self.quality),
            key_frames: match self.format {
                FilmFormat::HevcSparse => SPARSE_KEYS,
                _ => KeyFrames::Each,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_format_is_found_by_its_name() {
        for format in FilmFormat::ALL {
            assert_eq!(FilmFormat::from_key(format.key()), Some(format));
        }
        assert_eq!(FilmFormat::from_key("betamax"), None);
        assert_eq!(FilmFormat::ALL[0], FilmFormat::default());
        let style = FilmStyle {
            format: FilmFormat::Apv,
            quality: FilmQuality::High,
        };
        let text = serde_json::to_string(&style).unwrap();
        assert_eq!(text, r#"{"format":"apv","quality":"high"}"#);
        assert_eq!(serde_json::from_str::<FilmStyle>(&text).unwrap(), style);
    }
}
