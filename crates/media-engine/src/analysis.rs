//! Сведения о файле и форма волны — всё, что нужно библиотеке и дорожкам до показа.
use crate::{
    audio::AudioMixer,
    decode::audio::{AudioReader, AudioShape},
    error::{EngineError, Result},
    time::{FrameRate, MediaRange, MediaTime},
    timeline::{AudioFormat, PixelSize, PlaybackSpeed, Timeline},
};
use ffmpeg_next::{Rational, codec, color, ffi, format, media};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

mod bands;
mod camera;
mod loudness;

use bands::BandMeter;
use loudness::ProfileMeter;

pub use bands::{SoundBands, hear_bands};
pub use loudness::LoudnessProfile;

/// Сколько значений читать за раз.
const LISTENING_BLOCK: usize = 4096;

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
    /// Профиль съёмки, который назвала сама камера.
    pub marked_profile: Option<::color::Profile>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub codec: String,
}

/// Читает заголовок файла, не декодируя содержимое целиком.
pub fn probe(path: &Path) -> Result<MediaInfo> {
    probe_until(path, || false)
}

/// То же, пока `should_stop` не скажет «хватит»: тогда ответ — [`EngineError::Cancelled`]. FFmpeg спрашивает его перед каждым обращением к
/// файлу, поэтому медленный диск разбор не держит. Чтение, которое зависло внутри системы, прервать нельзя никому: такой поток
/// остаётся ждать.
pub fn probe_until(
    path: &Path,
    should_stop: impl Fn() -> bool + Clone + Send + 'static,
) -> Result<MediaInfo> {
    crate::ff::ensure_initialized()?;
    let input = format::input_with_interrupt(path, should_stop.clone()).map_err(|error| {
        if should_stop() {
            EngineError::Cancelled
        } else {
            EngineError::open(path, error)
        }
    })?;
    let video = crate::decode::video_stream(&input)
        .map(|stream| read_video(path, &input, &stream))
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

fn read_video(
    path: &Path,
    input: &format::context::Input,
    stream: &format::stream::Stream<'_>,
) -> Result<VideoInfo> {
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
        marked_profile: camera::marked_profile(path, input)?,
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

/// Файл слушают так, как он звучит в монтаже: сведение каналов в один меняет громкость.
const HEARING: AudioFormat = AudioFormat {
    sample_rate: 48_000,
    channels: 2,
};

/// Что узнали о звуке файла, прослушав его один раз.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeardFile {
    /// Пиковая громкость на каждый равный отрезок файла, от 0 до 1.
    pub peaks: Vec<f32>,
    pub loudness: LoudnessProfile,
}

/// Слушает файл от начала до конца: для картинки волны и для автоматики громкости.
pub fn listen(path: &Path, peaks_per_second: u32, cancel: &AtomicBool) -> Result<HeardFile> {
    let shape = AudioShape {
        format: HEARING,
        speed: PlaybackSpeed::NORMAL,
    };
    let mut reader = AudioReader::open(path, shape)?;
    let mut peaks = PeakMeter::new(peaks_per_second);
    let mut loudness = ProfileMeter::new(HEARING);
    let mut block = vec![0.0; LISTENING_BLOCK];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let read = reader.read(&mut block)?;
        for frame in block[..read].chunks_exact(usize::from(HEARING.channels)) {
            peaks.push(frame);
            loudness.push(frame);
        }
        if read < block.len() {
            break;
        }
    }
    Ok(HeardFile {
        peaks: peaks.finish(),
        loudness: loudness.finish(),
    })
}

/// Что слышно в монтаже, который ни в каком файле не лежит.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct HeardMontage {
    pub sound: HeardFile,
    pub bands: SoundBands,
}

/// Слушает отрезок `range` монтажа за один раз: и волну, и громкость, и частоты. Время услышанного идёт от начала
/// отрезка. Монтаж, часть которого не прозвучала, — отказ: по тишине вместо звука судить нельзя.
pub fn listen_to_montage(
    timeline: &Timeline,
    range: MediaRange,
    peaks_per_second: u32,
    cancel: &AtomicBool,
) -> Result<HeardMontage> {
    let mut mixer = AudioMixer::new();
    let mut peaks = PeakMeter::new(peaks_per_second);
    let mut loudness = ProfileMeter::new(HEARING);
    let mut bands = BandMeter::new(HEARING);
    let channels = usize::from(HEARING.channels);
    let sample = |at: MediaTime| at.to_samples(HEARING.sample_rate);
    let (mut at, end) = (sample(range.start), sample(range.end));
    let mut block = vec![0.0; LISTENING_BLOCK];
    while at < end {
        if cancel.load(Ordering::Relaxed) {
            return Err(EngineError::Cancelled);
        }
        let left = usize::try_from(end - at).unwrap_or(usize::MAX);
        let frames = left.min(LISTENING_BLOCK / channels);
        let portion = &mut block[..frames * channels];
        let mut issues = mixer.mix(timeline, HEARING, at, portion);
        if let Some(issue) = issues.pop() {
            return Err(issue.error);
        }
        for frame in portion.chunks_exact(channels) {
            peaks.push(frame);
            loudness.push(frame);
            bands.push(frame);
        }
        at += frames as i64;
    }
    Ok(HeardMontage {
        sound: HeardFile {
            peaks: peaks.finish(),
            loudness: loudness.finish(),
        },
        bands: bands.finish(),
    })
}

/// Собирает пики волны.
struct PeakMeter {
    length: usize,
    counted: usize,
    highest: f32,
    peaks: Vec<f32>,
}

impl PeakMeter {
    fn new(peaks_per_second: u32) -> Self {
        Self {
            length: (HEARING.sample_rate / peaks_per_second.max(1)).max(1) as usize,
            counted: 0,
            highest: 0.0,
            peaks: Vec::new(),
        }
    }

    fn push(&mut self, frame: &[f32]) {
        let highest = |peak: f32, sample: &f32| peak.max(sample.abs());
        self.highest = frame.iter().fold(self.highest, highest);
        self.counted += 1;
        if self.counted == self.length {
            self.close();
        }
    }

    fn close(&mut self) {
        self.peaks.push(self.highest.min(1.0));
        (self.highest, self.counted) = (0.0, 0);
    }

    fn finish(mut self) -> Vec<f32> {
        if self.counted > 0 {
            self.close();
        }
        self.peaks
    }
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

    /// Диск отдаёт файл по капле. Ответа больше не ждут — разбор бросают посередине, а не дочитывают положенные мегабайты.
    #[cfg(unix)]
    #[test]
    fn a_probe_of_a_slow_file_can_be_dropped() {
        use std::{
            io::Write as _,
            sync::Arc,
            time::{Duration, Instant},
        };
        let folder = std::env::temp_dir().join(format!("fcut-slow-probe-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let pipe = folder.join("slow.ts");
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let film = std::fs::read(quadrants()).unwrap();
        // Пишут не дольше этого: без отмены проверка упадёт, а не зависнет.
        let patience = Duration::from_secs(20);
        let began = Instant::now();
        let is_dropped = Arc::new(AtomicBool::new(false));
        std::thread::scope(|threads| {
            threads.spawn(|| {
                let mut slow = std::fs::OpenOptions::new().write(true).open(&pipe).unwrap();
                while began.elapsed() < patience {
                    // Ролик по кругу: конца у такого файла нет, и искать его начало FFmpeg будет долго.
                    let at = usize::try_from(began.elapsed().as_millis()).unwrap() % film.len();
                    if slow.write_all(&film[at..=at]).is_err() {
                        return;
                    }
                    if began.elapsed() > Duration::from_millis(100) {
                        is_dropped.store(true, Ordering::Relaxed);
                    }
                    std::thread::sleep(Duration::from_millis(1));
                }
            });
            let heard = Arc::clone(&is_dropped);
            let probed = probe_until(&pipe, move || heard.load(Ordering::Relaxed));
            assert_eq!(probed, Err(EngineError::Cancelled));
        });
        assert!(began.elapsed() < patience / 2);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn waveform_follows_loudness_and_can_be_cancelled() {
        let path = media(
            "steps.wav",
            "-f lavfi -i aevalsrc=if(lt(t\\,1)\\,0.1\\,0.8)*sin(2*PI*440*t):s=48000:d=2",
        );
        let peaks = listen(&path, 50, &AtomicBool::new(false)).unwrap().peaks;
        assert_eq!(peaks.len(), 100);
        // Один канал расходится на две колонки с той же общей мощностью: множитель 0,707.
        assert!((peaks[20] - 0.0707).abs() < 0.005 && (peaks[80] - 0.566).abs() < 0.01);
        assert_eq!(
            listen(&path, 50, &AtomicBool::new(true)),
            Err(EngineError::Cancelled)
        );
    }
}
