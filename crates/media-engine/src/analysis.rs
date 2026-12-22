//! Сведения о файле и форма волны — всё, что нужно библиотеке и дорожкам до показа.
use crate::{
    decode::audio::{AudioReader, AudioShape},
    error::{EngineError, Result},
    time::{FrameRate, MediaTime},
    timeline::{AudioFormat, PixelSize, PlaybackSpeed},
};
use ffmpeg_next::{Rational, codec, color, ffi, format, media};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

/// Сколько отсчётов читать за раз при построении формы волны.
const WAVEFORM_BLOCK: usize = 4096;

#[derive(Clone, Debug, PartialEq)]
pub struct MediaInfo {
    /// `None` у неподвижной картинки: её длину на таймлайне выбирает пользователь.
    pub duration: Option<MediaTime>,
    pub video: Option<VideoInfo>,
    pub audio: Option<AudioInfo>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    /// Размер, который видит зритель: с учётом поворота и формы пикселя.
    pub display_size: PixelSize,
    pub frame_rate: Option<FrameRate>,
    pub codec: String,
    pub high_dynamic_range: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub codec: String,
}

/// Читает заголовок файла, не декодируя содержимое целиком.
pub fn probe(path: &Path) -> Result<MediaInfo> {
    crate::ff::ensure_initialized()?;
    let input = format::input(path).map_err(|error| EngineError::open(path, error))?;
    let video = crate::decode::video_stream(&input)
        .map(|stream| read_video(path, &stream))
        .transpose()?;
    let audio = input
        .streams()
        .best(media::Type::Audio)
        .map(|stream| read_audio(path, &stream))
        .transpose()?;
    if video.is_none() && audio.is_none() {
        return Err(EngineError::open(path, "в файле нет ни видео, ни звука"));
    }
    let microseconds = Rational::new(1, ffi::AV_TIME_BASE);
    let duration = (!is_still_image(&input) && input.duration() > 0)
        .then(|| MediaTime::from_stream_units(input.duration(), microseconds));
    if duration.is_none() && !is_still_image(&input) {
        return Err(EngineError::open(path, "неизвестна длительность"));
    }
    Ok(MediaInfo {
        duration,
        video,
        audio,
    })
}

/// Картинки FFmpeg открывает отдельными модулями чтения: `image2`, `png_pipe`, `webp_pipe`…
fn is_still_image(input: &format::context::Input) -> bool {
    let name = input.format().name().to_owned();
    name == "image2" || name.ends_with("_pipe")
}

fn read_video(path: &Path, stream: &format::stream::Stream<'_>) -> Result<VideoInfo> {
    let decoder = codec::context::Context::from_parameters(stream.parameters())
        .and_then(|context| context.decoder().video())
        .map_err(|error| EngineError::open(path, error))?;
    let presentation = crate::decode::stream::read_presentation(stream);
    let (right, bottom) = crate::ff::stream_header::hidden_edge(stream);
    let width = (f64::from(decoder.width().saturating_sub(right)) * presentation.pixel_aspect)
        .round() as u32;
    let height = decoder.height().saturating_sub(bottom);
    if width == 0 || height == 0 {
        return Err(EngineError::open(path, "неизвестен размер кадра"));
    }
    let rate = stream.avg_frame_rate();
    Ok(VideoInfo {
        display_size: if presentation.quarter_turns % 2 == 1 {
            PixelSize {
                width: height,
                height: width,
            }
        } else {
            PixelSize { width, height }
        },
        frame_rate: (rate.numerator() > 0 && rate.denominator() > 0).then(|| FrameRate {
            numerator: rate.numerator() as u32,
            denominator: rate.denominator() as u32,
        }),
        codec: codec_name(stream),
        high_dynamic_range: matches!(
            decoder.color_transfer_characteristic(),
            color::TransferCharacteristic::SMPTE2084 | color::TransferCharacteristic::ARIB_STD_B67
        ),
    })
}

fn read_audio(path: &Path, stream: &format::stream::Stream<'_>) -> Result<AudioInfo> {
    let decoder = codec::context::Context::from_parameters(stream.parameters())
        .and_then(|context| context.decoder().audio())
        .map_err(|error| EngineError::open(path, error))?;
    Ok(AudioInfo {
        sample_rate: decoder.rate(),
        channels: decoder.channels(),
        codec: codec_name(stream),
    })
}

fn codec_name(stream: &format::stream::Stream<'_>) -> String {
    stream.parameters().id().name().to_owned()
}

/// Пиковая громкость на каждый равный отрезок файла, от 0 до 1.
pub fn waveform(path: &Path, peaks_per_second: u32, cancel: &AtomicBool) -> Result<Vec<f32>> {
    let format = AudioFormat {
        sample_rate: 48_000,
        channels: 1,
    };
    let mut reader = AudioReader::open(
        path,
        AudioShape {
            format,
            speed: PlaybackSpeed::NORMAL,
            effects: Vec::new(),
        },
    )?;
    let samples_per_peak = (format.sample_rate / peaks_per_second.max(1)).max(1) as usize;
    let mut peaks = Vec::new();
    let mut current = 0f32;
    let mut counted = 0;
    let mut block = vec![0.0; WAVEFORM_BLOCK];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let read = reader.read(&mut block)?;
        for sample in &block[..read] {
            current = current.max(sample.abs());
            counted += 1;
            if counted == samples_per_peak {
                peaks.push(current.min(1.0));
                (current, counted) = (0.0, 0);
            }
        }
        if read < block.len() {
            break;
        }
    }
    if counted > 0 {
        peaks.push(current.min(1.0));
    }
    Ok(peaks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::*;

    fn image_path() -> std::path::PathBuf {
        media(
            "one.png",
            "-f lavfi -i color=red:s=64x36 -frames:v 1 -update 1",
        )
    }

    #[test]
    fn probe_reports_what_the_viewer_will_see() {
        let info = probe(&quadrants()).unwrap();
        let video = info.video.unwrap();
        assert_eq!(video.display_size, CANVAS);
        assert_eq!(
            video.frame_rate,
            Some(FrameRate {
                numerator: 30,
                denominator: 1
            })
        );
        assert_eq!(
            (video.codec.as_str(), video.high_dynamic_range),
            ("h264", false)
        );
        assert!((info.duration.unwrap().as_secs_f64() - 2.0).abs() < 0.05);
        assert_eq!(info.audio, None);

        let image = probe(&image_path()).unwrap();
        assert_eq!(image.duration, None);
        assert!(image.video.is_some());

        let sound = media("beep.wav", "-f lavfi -i sine=sample_rate=44100:duration=1");
        let sound = probe(&sound).unwrap();
        assert!(sound.video.is_none());
        assert_eq!(sound.audio.unwrap().sample_rate, 44_100);

        // Песня с обложкой — это звук, а не видео.
        let cover = image_path();
        let song = media(
            "song.mp3",
            &format!(
                "-f lavfi -i sine=duration=1 -i {} -map 0 -map 1 -c:v mjpeg -disposition:v attached_pic",
                cover.display()
            ),
        );
        let song = probe(&song).unwrap();
        assert!(song.video.is_none() && song.audio.is_some());

        assert!(matches!(
            probe(Path::new("/nonexistent.mp4")),
            Err(EngineError::SourceMissing(_))
        ));
        assert!(matches!(
            probe(Path::new(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/Cargo.toml"
            ))),
            Err(EngineError::Open { .. })
        ));
    }

    #[test]
    fn waveform_follows_loudness_and_can_be_cancelled() {
        let path = media(
            "steps.wav",
            "-f lavfi -i aevalsrc=if(lt(t\\,1)\\,0.1\\,0.8)*sin(2*PI*440*t):s=48000:d=2",
        );
        let peaks = waveform(&path, 50, &AtomicBool::new(false)).unwrap();
        assert_eq!(peaks.len(), 100);
        assert!((peaks[20] - 0.1).abs() < 0.01 && (peaks[80] - 0.8).abs() < 0.01);
        assert_eq!(
            waveform(&path, 50, &AtomicBool::new(true)),
            Err(EngineError::Cancelled)
        );
    }
}
